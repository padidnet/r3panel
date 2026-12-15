//! r3panel-helper: privileged, one-shot system convergence.
//!
//! Installed in `libexec`, root-owned, never setuid, started only by systemd:
//! a path unit for queue activity and a timer for purges. It has no network
//! listener and no free-form command interface. The queue names tenant ids; the
//! desired state is read from the panel database.
//!
//! `reconcile` drains the queue, converges each tenant, reloads nginx/php-fpm
//! when routing changed, and purges expired tenants. `purge` does the last part
//! alone.

#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

mod safe_fs;
mod verified;

use safe_fs::Dir;

use r3panel::{
    config, cron, databases, domains, hosting, keys, map, names, plan, queue, quota, secrets,
    store, txt,
};

const USAGE: &str = "\
r3panel-helper <command>

Commands:
  boot        recreate per-user runtime directories/readiness before nginx/fpm
  reconcile   converge users named in the queue, then purge expired ones
  purge       remove users whose retention period expired
  version     print the version

Options:
  --config PATH   configuration file (default /etc/r3panel/r3panel.conf)
";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if !effective_uid_is_root() {
        eprintln!("r3panel-helper: must be started by systemd as root");
        return ExitCode::from(77);
    }
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("r3panel-helper: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    let mut config_path = PathBuf::from(config::DEFAULT_PATH);
    let mut command = None;
    let mut iter = args.into_iter();
    while let Some(argument) = iter.next() {
        match argument.as_str() {
            "--config" => {
                config_path = PathBuf::from(iter.next().ok_or("--config needs a path")?);
            }
            other if command.is_none() => command = Some(other.to_string()),
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }

    let command = command.ok_or("missing command")?;
    if command == "version" {
        println!("r3panel-helper {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    safe_fs::require_supported()?;
    let config = config::Config::load(&config_path).map_err(|error| error.to_string())?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database).map_err(|error| error.to_string())?;
    store.migrate().map_err(|error| error.to_string())?;
    let mut runner = Runner::root(&config.mysql_bin, &config.crontab_bin);

    match command.as_str() {
        "boot" => boot(&config, &store, &mut runner),
        "reconcile" => reconcile(&config, &mut store, &mut runner),
        "purge" => purge(&config, &mut store, &mut runner),
        other => Err(format!("unknown command `{other}`")),
    }
}

/// Execute privileged commands. `mock` records commands instead of running
/// them, which lets the reconciler be tested without root.
struct Runner {
    mock: bool,
    mock_output: Option<(String, String)>,
    mysql: String,
    crontab: String,
    log: Vec<String>,
}

impl Runner {
    fn is_mock(&self) -> bool {
        self.mock
    }

    fn group_gid(&mut self, name: &str) -> Result<u32, String> {
        if self.mock {
            return Ok(0);
        }
        let output = self
            .output("getent", &["group".into(), name.into()])?
            .ok_or_else(|| format!("group {name} does not exist"))?;
        let gid = output
            .trim()
            .split(':')
            .nth(2)
            .ok_or_else(|| format!("malformed group entry for {name}"))?;
        gid.parse()
            .map_err(|_| format!("malformed gid for group {name}"))
    }

    fn root(mysql: &str, crontab: &str) -> Self {
        Self {
            mock: false,
            mock_output: None,
            mysql: mysql.to_string(),
            crontab: crontab.to_string(),
            log: Vec::new(),
        }
    }

    #[cfg(test)]
    fn mock() -> Self {
        Self {
            mock: true,
            mock_output: None,
            mysql: "mysql".to_string(),
            crontab: "crontab".to_string(),
            log: Vec::new(),
        }
    }

    fn exec(&mut self, program: &str, args: &[String]) -> Result<(), String> {
        let line = format!("{program} {}", args.join(" "));
        self.log.push(line.clone());
        if self.mock {
            return Ok(());
        }
        let status = Command::new(program)
            .args(args)
            .status()
            .map_err(|error| format!("{line}: {error}"))?;
        if !status.success() {
            return Err(format!("{line}: exited {status}"));
        }
        Ok(())
    }

    fn exec_ok(&mut self, program: &str, args: &[String]) {
        if let Err(error) = self.exec(program, args) {
            eprintln!("warning: {error}");
        }
    }

    fn output(&mut self, program: &str, args: &[String]) -> Result<Option<String>, String> {
        if self.mock {
            self.log.push(format!("{program} {}", args.join(" ")));
            if let Some((expected, output)) = &self.mock_output {
                if expected == program {
                    return Ok(Some(output.clone()));
                }
            }
            return Ok(None);
        }
        let output = Command::new(program)
            .args(args)
            .output()
            .map_err(|error| format!("{program}: {error}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()))
    }

    fn sql(&mut self, sql: &str) -> Result<(), String> {
        self.run_mysql(sql, sql)
    }

    /// Execute SQL carrying a password, logging a redacted copy.
    fn sql_secret(&mut self, sql: &str, secret: &str) -> Result<(), String> {
        let logged = if secret.is_empty() {
            sql.to_string()
        } else {
            sql.replace(secret, "<redacted>")
        };
        self.run_mysql(sql, &logged)
    }

    fn run_mysql(&mut self, sql: &str, logged: &str) -> Result<(), String> {
        self.log.push(format!("mysql << {logged}"));
        if self.mock {
            return Ok(());
        }
        let mut child = Command::new(&self.mysql)
            .args(["--protocol=socket", "-uroot"])
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|error| format!("mysql: {error}"))?;
        child
            .stdin
            .as_mut()
            .ok_or("mysql: no stdin")?
            .write_all(sql.as_bytes())
            .map_err(|error| format!("mysql: {error}"))?;
        let status = child.wait().map_err(|error| format!("mysql: {error}"))?;
        if !status.success() {
            return Err(format!("mysql: exited {status}"));
        }
        Ok(())
    }

    fn crontab(&mut self, user: &str, content: &str) -> Result<(), String> {
        let args = vec!["-u".to_string(), user.to_string(), "-".to_string()];
        if self.mock {
            let flat = content.replace('\n', "\\n");
            self.log
                .push(format!("crontab {} << {flat}", args.join(" ")));
            return Ok(());
        }
        self.log.push(format!("crontab {}", args.join(" ")));
        let mut child = Command::new(&self.crontab)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("crontab: {error}"))?;
        child
            .stdin
            .as_mut()
            .ok_or("crontab: no stdin")?
            .write_all(content.as_bytes())
            .map_err(|error| format!("crontab: {error}"))?;
        let output = child
            .wait_with_output()
            .map_err(|error| format!("crontab: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "crontab -u {user} -: exited {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(())
    }

    fn crontab_remove(&mut self, user: &str) {
        let args = vec!["-u".to_string(), user.to_string(), "-r".to_string()];
        self.exec_ok(&self.crontab.clone(), &args);
    }
}

/// Recreate volatile per-user runtime state after boot (before php-fpm/nginx).
fn boot(config: &config::Config, store: &store::Store, runner: &mut Runner) -> Result<(), String> {
    let web_gid = if runner.is_mock() {
        None
    } else {
        Some(runner.group_gid(names::WEB_GROUP)?)
    };
    for user in store.users().map_err(|error| error.to_string())? {
        if user.state != "running" {
            continue;
        }
        derived_root(config, &user)?;
        ensure_run_dir(config, &user, web_gid)?;
        let home = Dir::open(&names::home(&config.user_root, &user.username))?;
        ensure_web_dirs(config, store, &user, &home, web_gid)?;
        write_ready(config, &user)?;
        // /run is volatile: recreate per-job cron wrappers and the crontab.
        write_crontab(config, runner, store, &user)?;
    }
    Ok(())
}

/// Drain the queue, converge every requested tenant, then purge expired ones.
fn reconcile(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
) -> Result<(), String> {
    let mut verified = verified::Verified::open(&config.verified_db)?;
    let mut routing_changed = false;
    loop {
        let ids = queue::pending(&config.run_dir).map_err(|error| error.to_string())?;
        if ids.is_empty() {
            break;
        }
        for id in ids {
            let user = store.user(id).map_err(|error| error.to_string())?;
            if let Some(user) = user {
                match converge(config, store, runner, &user) {
                    Ok(changed) => routing_changed |= changed,
                    Err(error) => {
                        eprintln!("user {id}: {error}");
                        let _ = store.set_state(id, hosting::State::Error, now());
                    }
                }
            }
            queue::remove(&config.run_dir, id).map_err(|error| error.to_string())?;
        }
        verify_domains(config, store, runner, &mut verified)?;
        sync_sshd(config, store, runner)?;
        let map_changed = sync_map(config, store, &verified)?;
        if routing_changed || map_changed {
            reload_nginx(config, runner)?;
            routing_changed = false;
        }
    }
    verify_domains(config, store, runner, &mut verified)?;
    sync_sshd(config, store, runner)?;
    let map_changed = sync_map(config, store, &verified)?;
    if routing_changed || map_changed {
        reload_nginx(config, runner)?;
    }
    purge(config, store, runner)
}

/// Converge one tenant to its desired state. Returns whether routing changed.
fn converge(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    user: &store::User,
) -> Result<bool, String> {
    let root = derived_root(config, user)?;
    match user.state.as_str() {
        "starting" | "running" => {
            provision(config, store, runner, user, &root)?;
            Ok(true)
        }
        "stopping" | "stopped" => {
            remove_ready(config, user)?;
            remove_all_pools(config, runner, &user.username)?;
            let web_gid = if runner.is_mock() {
                None
            } else {
                Some(runner.group_gid(names::WEB_GROUP)?)
            };
            let home_path = names::home(&config.user_root, &user.username);
            if home_path.is_dir() {
                let home = Dir::open(&home_path)?;
                ensure_web_dirs(config, store, user, &home, web_gid)?;
            }
            write_authorized_keys(config, runner, store, user)?;
            runner.sql(&plan::database_account_sql(&user.username))?;
            sync_databases(config, store, runner, user)?;
            clear_crontab(config, runner, &user.username)?;
            if user.state == "stopping" {
                let now = now();
                audit(store, Some(user.id), "helper.stop", "", now)?;
                store
                    .set_state(user.id, hosting::State::Stopped, now)
                    .map_err(|error| error.to_string())?;
            }
            Ok(true)
        }
        "deleting" => {
            delete(config, store, runner, user, &root)?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn derived_root(config: &config::Config, user: &store::User) -> Result<PathBuf, String> {
    let root = names::home(&config.user_root, &user.username);
    if Path::new(&user.root) != root.as_path() {
        return Err(format!(
            "user {} root {} does not match derived {}",
            user.id,
            user.root,
            root.display()
        ));
    }
    Ok(root)
}

fn audit(
    store: &mut store::Store,
    tenant_id: Option<i64>,
    action: &str,
    detail: &str,
    now: i64,
) -> Result<(), String> {
    store
        .audit(None, tenant_id, action, detail, now)
        .map_err(|error| error.to_string())
}

fn provision(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    user: &store::User,
    root: &Path,
) -> Result<(), String> {
    let web_gid = if runner.is_mock() {
        None
    } else {
        Some(runner.group_gid(names::WEB_GROUP)?)
    };
    remove_ready(config, user)?;
    ensure_user(runner, user, root)?;
    let home = ensure_tree(config, user, web_gid)?;
    ensure_web_dirs(config, store, user, &home, web_gid)?;
    ensure_run_dir(config, user, web_gid)?;
    ensure_quota(config, runner, user, root)?;
    runner.sql(&plan::database_account_sql(&user.username))?;
    sync_databases(config, store, runner, user)?;
    sync_pools(config, store, runner, user)?;
    write_authorized_keys(config, runner, store, user)?;
    write_ready(config, user)?;
    write_crontab(config, runner, store, user)?;
    runner.exec(
        "systemctl",
        &[
            "enable".into(),
            "--now".into(),
            names::dufs_service(&user.username),
        ],
    )?;
    runner.exec(
        "systemctl",
        &[
            "enable".into(),
            "--now".into(),
            names::files_socket_unit(&user.username),
        ],
    )?;
    let now = now();
    audit(store, Some(user.id), "helper.provision", "", now)?;
    store
        .set_state(user.id, hosting::State::Running, now)
        .map_err(|error| error.to_string())
}

fn ensure_user(runner: &mut Runner, account: &store::User, root: &Path) -> Result<(), String> {
    let user = names::unix_user(&account.username);
    let entry = runner.output("getent", &["passwd".into(), user.clone()])?;
    if let Some(entry) = entry {
        let fields: Vec<&str> = entry.trim().split(':').collect();
        if fields.len() < 4 {
            return Err(format!("malformed passwd entry for {user}"));
        }
        let uid: u32 = fields[2]
            .parse()
            .map_err(|_| format!("malformed uid for {user}"))?;
        let gid: u32 = fields[3]
            .parse()
            .map_err(|_| format!("malformed gid for {user}"))?;
        if uid != account.id as u32 || gid != account.id as u32 {
            return Err(format!(
                "existing account {user} has uid/gid {uid}/{gid}, expected {0}/{0}",
                account.id
            ));
        }
        return unlock_ssh_account(runner, &user);
    }
    runner.exec(
        "groupadd",
        &[
            "--system".into(),
            "--gid".into(),
            account.id.to_string(),
            user.clone(),
        ],
    )?;
    runner.exec(
        "useradd",
        &[
            "--system".into(),
            "--uid".into(),
            account.id.to_string(),
            "--gid".into(),
            account.id.to_string(),
            "--home-dir".into(),
            root.display().to_string(),
            "--no-create-home".into(),
            "--shell".into(),
            "/usr/sbin/nologin".into(),
            user.clone(),
        ],
    )?;
    unlock_ssh_account(runner, &user)
}

/// Public-key-only SFTP accounts must not carry a locked password marker:
/// OpenSSH rejects locked accounts even for public-key authentication. `*`
/// allows key login while no password can match; sshd also disables password
/// and keyboard-interactive authentication for tenant accounts.
fn unlock_ssh_account(runner: &mut Runner, user: &str) -> Result<(), String> {
    runner.exec(
        "usermod",
        &["--password".into(), "*".into(), user.to_string()],
    )
}

fn ensure_run_dir(
    config: &config::Config,
    user: &store::User,
    web_gid: Option<u32>,
) -> Result<(), String> {
    let run = Dir::open(&config.run_dir)?;
    let owner = web_gid.map(|gid| (user.id as u32, gid));
    let mode = if web_gid.is_some() { 0o510 } else { 0o750 };
    let dir = run.ensure_child(&user.username, mode, owner)?;
    let backend_owner = web_gid.map(|_| (user.id as u32, user.id as u32));
    dir.ensure_child("dufs", 0o700, backend_owner)?;
    Ok(())
}

fn ensure_tree(
    config: &config::Config,
    user: &store::User,
    web_gid: Option<u32>,
) -> Result<Dir, String> {
    let anchor = Dir::open(&config.user_root)?;
    let home_owner = web_gid.map(|gid| (user.id as u32, gid));
    let home_mode = if web_gid.is_some() { 0o2750 } else { 0o750 };
    let home = anchor.ensure_child(&user.username, home_mode, home_owner)?;
    let own_owner = web_gid.map(|_| (user.id as u32, user.id as u32));
    home.ensure_child("tmp", 0o700, own_owner)?;
    home.ensure_child("public_html", home_mode, home_owner)?;
    let logs = home.ensure_child("logs", 0o700, own_owner)?;
    logs.ensure_child("cron", 0o700, own_owner)?;
    Ok(home)
}

fn ensure_web_dirs(
    _config: &config::Config,
    store: &store::Store,
    user: &store::User,
    home: &Dir,
    web_gid: Option<u32>,
) -> Result<(), String> {
    let owner = web_gid.map(|gid| (user.id as u32, gid));
    let mode = if web_gid.is_some() { 0o2750 } else { 0o750 };
    for domain in store
        .domains()
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|domain| domain.user_id == user.id)
    {
        let path = domains::normalize_web_path(&domain.web_path)
            .map_err(|error| format!("domain {}: {error}", domain.host))?;
        ensure_relative_dir(home, &path, mode, owner)
            .map_err(|error| format!("domain {} web_path {path}: {error}", domain.host))?;
    }
    Ok(())
}

fn ensure_relative_dir(
    home: &Dir,
    path: &str,
    mode: u32,
    owner: Option<(u32, u32)>,
) -> Result<(), String> {
    let components: Vec<&str> = path.split('/').collect();
    if components.is_empty() || components.iter().any(|part| part.is_empty()) {
        return Err("empty path component".to_string());
    }
    let mut current: Option<Dir> = None;
    for component in components {
        let child = match current.as_ref() {
            Some(parent) => parent.ensure_child(component, mode, owner)?,
            None => home.ensure_child(component, mode, owner)?,
        };
        current = Some(child);
    }
    Ok(())
}

fn ensure_quota(
    config: &config::Config,
    runner: &mut Runner,
    user: &store::User,
    root: &Path,
) -> Result<(), String> {
    if user.quota_mb == 0 || config.quota_backend == "none" {
        return Ok(());
    }
    let mount = &config.user_root;
    let backend = match config.quota_backend.as_str() {
        "xfs" => plan::QuotaBackend::Xfs,
        "ext4" => plan::QuotaBackend::Ext4,
        _ => {
            let output = runner.output(
                "stat",
                &[
                    "-f".into(),
                    "-c".into(),
                    "%T".into(),
                    mount.display().to_string(),
                ],
            )?;
            match output.as_deref().map(str::trim) {
                Some("xfs") => plan::QuotaBackend::Xfs,
                Some("ext2/ext3") | Some("ext4") => plan::QuotaBackend::Ext4,
                other => {
                    return Err(format!(
                        "unsupported filesystem for quotas: {}",
                        other.unwrap_or("unknown")
                    ))
                }
            }
        }
    };
    let quota = quota::validate(user.quota_mb).map_err(|error| error.to_string())?;
    for command in plan::quota_commands(backend, mount, root, user.id, quota) {
        let (program, args) = command.split_first().ok_or("empty quota command")?;
        runner.exec(program, args)?;
    }
    Ok(())
}

fn write_pool(config: &config::Config, user: &store::User, php: &str) -> Result<bool, String> {
    let path = plan::pool_path(config, php, &user.username);
    let content = plan::pool_config(user, php, config);
    if fs::read_to_string(&path).ok().as_deref() == Some(content.as_str()) {
        return Ok(false);
    }
    let directory = path.parent().ok_or("pool path has no parent")?;
    if !directory.is_dir() {
        return Err(format!("pool directory {} is missing", directory.display()));
    }
    trusted_directory(directory, !cfg!(test))?;
    let temporary = path.with_extension("conf.tmp");
    fs::write(&temporary, content.as_bytes())
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(0o644))
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::rename(&temporary, &path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(true)
}

fn sync_pools(
    config: &config::Config,
    store: &store::Store,
    runner: &mut Runner,
    user: &store::User,
) -> Result<(), String> {
    let domains = store.domains().map_err(|error| error.to_string())?;
    if !config.php_versions.iter().any(|php| php == &user.php) {
        return Err(format!("user PHP version {} is not configured", user.php));
    }
    for domain in domains.iter().filter(|domain| domain.user_id == user.id) {
        if !config.php_versions.iter().any(|php| php == &domain.php) {
            return Err(format!(
                "domain {} PHP version {} is not configured",
                domain.host, domain.php
            ));
        }
    }
    let mut changed = Vec::new();
    for php in &config.php_versions {
        let wanted = php.as_str() == user.php
            || domains
                .iter()
                .any(|domain| domain.user_id == user.id && domain.php == *php);
        let path = plan::pool_path(config, php, &user.username);
        if wanted {
            if write_pool(config, user, php)? {
                changed.push(php);
            }
        } else if path.exists() {
            trusted_directory(path.parent().ok_or("pool path has no parent")?, !cfg!(test))?;
            fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            changed.push(php);
        }
    }
    for php in changed {
        validate_and_reload_fpm(config, runner, php)?;
    }
    Ok(())
}

fn remove_all_pools(
    config: &config::Config,
    runner: &mut Runner,
    username: &str,
) -> Result<(), String> {
    for php in &config.php_versions {
        let path = plan::pool_path(config, php, username);
        if path.exists() {
            trusted_directory(path.parent().ok_or("pool path has no parent")?, !cfg!(test))?;
            fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            validate_and_reload_fpm(config, runner, php)?;
        }
    }
    Ok(())
}

fn trusted_directory(directory: &Path, strict: bool) -> Result<(), String> {
    if !strict {
        return Ok(());
    }
    let metadata = fs::symlink_metadata(directory)
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    if !metadata.file_type().is_dir()
        || metadata.uid() != 0
        || metadata.permissions().mode() & 0o022 != 0
    {
        return Err(format!(
            "directory {} must be root-owned and not group/other writable",
            directory.display()
        ));
    }
    Ok(())
}

fn validate_and_reload_fpm(
    config: &config::Config,
    runner: &mut Runner,
    php: &str,
) -> Result<(), String> {
    let binary = config.php_fpm_bin.replace("{version}", php);
    let service = config.php_fpm_service.replace("{version}", php);
    runner.exec(&binary, &["-t".into()])?;
    runner.exec("systemctl", &["reload".into(), service])
}

/// Query the verification record for a binding.
fn txt_record_matches(
    config: &config::Config,
    runner: &mut Runner,
    domain: &store::Domain,
) -> bool {
    let name = domains::verification_name(&domain.host);
    let expected = format!("r3panel-verify={}", domain.token);
    match runner.output(&config.dns_txt_bin, &["+short".into(), "TXT".into(), name]) {
        Ok(Some(output)) => txt::txt_matches(&output, &expected),
        Ok(None) => false,
        Err(error) => {
            eprintln!("verify {}: {error}", domain.host);
            false
        }
    }
}

/// Check pending hostnames and periodically re-validate verified ones.
///
/// A failed re-validation keeps the host routed for a grace period, so a
/// transient resolver failure cannot take a working site offline. Only a
/// sustained failure removes the proof and the routing entry.
fn verify_domains(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    verified: &mut verified::Verified,
) -> Result<(), String> {
    let now = now();
    let reverify_secs = config.domain_reverify_days.saturating_mul(86_400);
    let grace_secs = config.domain_reverify_grace_hours.saturating_mul(3_600);
    let mut present = Vec::new();
    let domains = store.domains().map_err(|error| error.to_string())?;

    for domain in domains {
        present.push(domain.host.clone());

        if let Some(entry) = verified.get(&domain.host)? {
            if entry.tenant_id == domain.user_id && entry.token == domain.token {
                let due = now.saturating_sub(entry.verified_at) >= reverify_secs;
                if !due {
                    if domain.status != "verified" {
                        store
                            .mark_verified(&domain.host, now)
                            .map_err(|error| error.to_string())?;
                    }
                    continue;
                }
                if let Some(checked) = entry.checked_at {
                    if now.saturating_sub(checked) < config.domain_verify_interval {
                        continue;
                    }
                }
                if txt_record_matches(config, runner, &domain) {
                    if domain.status != "verified" {
                        audit(
                            store,
                            Some(domain.user_id),
                            "domain.verified",
                            &domain.host,
                            now,
                        )?;
                    }
                    verified.upsert_success(&domain.host, domain.user_id, &domain.token, now)?;
                    store
                        .mark_verified(&domain.host, now)
                        .map_err(|error| error.to_string())?;
                } else {
                    let failed_at = verified.mark_failure(&domain.host, now)?;
                    let elapsed = now.saturating_sub(failed_at);
                    if elapsed >= grace_secs {
                        audit(
                            store,
                            Some(domain.user_id),
                            "domain.revoked",
                            &domain.host,
                            now,
                        )?;
                        verified.remove(&domain.host)?;
                        store
                            .mark_checked(&domain.host, now)
                            .map_err(|error| error.to_string())?;
                        eprintln!(
                            "revalidation expired for {}; removed from routing",
                            domain.host
                        );
                    } else {
                        if domain.status != "failing" {
                            audit(
                                store,
                                Some(domain.user_id),
                                "domain.failing",
                                &domain.host,
                                now,
                            )?;
                        }
                        store
                            .mark_failing(&domain.host, now)
                            .map_err(|error| error.to_string())?;
                        eprintln!(
                            "revalidation failed for {}; {}s of grace remaining",
                            domain.host,
                            grace_secs - elapsed
                        );
                    }
                }
                continue;
            }
            audit(
                store,
                Some(domain.user_id),
                "domain.revoked",
                &domain.host,
                now,
            )?;
            verified.remove(&domain.host)?;
        }

        if let Some(checked) = domain.checked_at {
            if now.saturating_sub(checked) < config.domain_verify_interval {
                continue;
            }
        }
        if txt_record_matches(config, runner, &domain) {
            if domain.status != "verified" {
                audit(
                    store,
                    Some(domain.user_id),
                    "domain.verified",
                    &domain.host,
                    now,
                )?;
            }
            verified.upsert_success(&domain.host, domain.user_id, &domain.token, now)?;
            store
                .mark_verified(&domain.host, now)
                .map_err(|error| error.to_string())?;
        } else {
            verified.remove(&domain.host)?;
            store
                .mark_checked(&domain.host, now)
                .map_err(|error| error.to_string())?;
        }
    }

    verified.retain(&present)
}

/// Regenerate the routing map from the database. Only root does this; targets
/// are derived from the tenant id and only DNS-verified hosts are included.
fn sync_map(
    config: &config::Config,
    store: &store::Store,
    verified: &verified::Verified,
) -> Result<bool, String> {
    trusted_directory(
        config.nginx_map.parent().ok_or("map path has no parent")?,
        !cfg!(test),
    )?;
    let users: std::collections::HashMap<i64, store::User> = store
        .users()
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|user| (user.id, user))
        .collect();
    let mut rows = Vec::new();
    for domain in store.domains().map_err(|error| error.to_string())? {
        if let Some(entry) = verified.get(&domain.host)? {
            if entry.tenant_id == domain.user_id && entry.token == domain.token {
                let Some(owner) = users.get(&domain.user_id) else {
                    continue;
                };
                let socket =
                    names::domain_socket(&config.run_dir, &owner.username, &domain.php, &owner.php);
                rows.push((
                    domain.host,
                    owner.username.clone(),
                    domain.web_path.clone(),
                    socket.display().to_string(),
                ));
            }
        }
    }
    let content = map::render_checked(&rows, config).map_err(|error| error.to_string())?;
    let current = fs::read_to_string(&config.nginx_map).unwrap_or_default();
    if current == content {
        return Ok(false);
    }
    map::write(&config.nginx_map, &content)
        .map_err(|error| format!("{}: {error}", config.nginx_map.display()))?;
    Ok(true)
}

fn reload_nginx(config: &config::Config, runner: &mut Runner) -> Result<(), String> {
    runner.exec(&config.nginx_bin, &["-t".into()])?;
    runner.exec(
        "systemctl",
        &["reload".into(), config.nginx_service.clone()],
    )
}

fn write_ready(config: &config::Config, user: &store::User) -> Result<(), String> {
    let run = Dir::open(&config.run_dir)?;
    let dir = run.child(&user.username)?;
    dir.write("ready", b"", 0o644, None)
}

fn remove_ready(config: &config::Config, user: &store::User) -> Result<(), String> {
    let run = Dir::open(&config.run_dir)?;
    run.remove_in_child(&user.username, "ready")
}

fn remove_run_dir(config: &config::Config, username: &str) -> Result<(), String> {
    let run = Dir::open(&config.run_dir)?;
    run.remove_tree(username)
}

fn clear_crontab(
    config: &config::Config,
    runner: &mut Runner,
    username: &str,
) -> Result<(), String> {
    let run = Dir::open(&config.run_dir)?;
    run.remove_in_child(username, "cron").map(|_| ()).ok();
    let content = cron::render_crontab(&[]);
    runner.crontab(&names::unix_user(username), &content)
}

fn write_crontab(
    config: &config::Config,
    runner: &mut Runner,
    store: &store::Store,
    user: &store::User,
) -> Result<(), String> {
    let home = Dir::open(&names::home(&config.user_root, &user.username))?;
    let own_owner = if runner.is_mock() {
        None
    } else {
        Some((user.id as u32, user.id as u32))
    };
    let logs = home.ensure_child("logs", 0o700, own_owner)?;
    let _log_dir = logs.ensure_child("cron", 0o700, own_owner)?;
    let run = Dir::open(&config.run_dir)?;
    let dir = run.child(&user.username)?;
    dir.remove_tree("cron")?;
    let root_owner = if runner.is_mock() { None } else { Some((0, 0)) };
    let cron_dir = dir.ensure_child("cron", 0o711, root_owner)?;
    let mut lines = Vec::new();
    for job in store
        .cron_jobs(user.id)
        .map_err(|error| error.to_string())?
    {
        if !job.enabled {
            continue;
        }
        let schedule = cron::validate_schedule(&job.schedule)
            .map_err(|error| format!("cron job {}: {error}", job.id))?;
        let command = cron::validate_command(&job.command)
            .map_err(|error| format!("cron job {}: {error}", job.id))?;
        let timeout = cron::validate_timeout(job.timeout_seconds)
            .map_err(|error| format!("cron job {}: {error}", job.id))?;
        let memory = cron::validate_memory(job.memory_mb)
            .map_err(|error| format!("cron job {}: {error}", job.id))?;
        let log_path = names::home(&config.user_root, &user.username)
            .join("logs/cron")
            .join(format!("{}.log", job.id))
            .display()
            .to_string();
        let script = cron::render_job_script(
            job.id,
            &command,
            &log_path,
            &config.cron_timeout_bin,
            timeout,
            memory,
        );
        cron_dir.write(&job.id.to_string(), script.as_bytes(), 0o644, root_owner)?;
        let wrapper = names::run_dir(&config.run_dir, &user.username)
            .join("cron")
            .join(job.id.to_string())
            .display()
            .to_string();
        lines.push((schedule, format!("/bin/sh {}", cron::shell_quote(&wrapper))));
    }
    let content = cron::render_crontab(&lines);
    runner.crontab(&names::unix_user(&user.username), &content)
}

fn sync_databases(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    user: &store::User,
) -> Result<(), String> {
    let rows = store
        .user_databases(user.id)
        .map_err(|error| error.to_string())?;
    let mut active = Vec::new();
    let mut dropped = false;
    for database in rows {
        let name = databases::validate_stored_name(&user.username, &database.name)
            .map_err(|error| format!("database {}: {error}", database.id))?;
        match database.state.as_str() {
            "active" => active.push((name, database.id, database.password_user)),
            "deleting" => {
                runner.sql(&plan::database_password_drop_sql(&name))?;
                runner.sql(&plan::database_drop_sql(&name))?;
                store
                    .remove_user_database(user.id, database.id)
                    .map_err(|error| error.to_string())?;
                dropped = true;
            }
            other => {
                return Err(format!(
                    "database {} has unknown state {other}",
                    database.id
                ))
            }
        }
    }
    if dropped {
        runner.sql(&plan::database_revoke_all_sql(&user.username))?;
    }
    let key = if active.iter().any(|(_, _, password_user)| *password_user) {
        Some(
            secrets::SecretKey::load(&config.state_dir)
                .map_err(|error| format!("database secret key: {error}"))?,
        )
    } else {
        None
    };
    for (name, database_id, password_user) in active {
        runner.sql(&plan::database_create_sql(
            &user.username,
            &name,
            &config.db_charset,
            &config.db_collation,
        ))?;
        if password_user {
            let secret = store
                .database_secret(database_id)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| format!("database {database_id}: password secret is missing"))?;
            let key = key.as_ref().ok_or("database secret key is missing")?;
            let password = key
                .open(&name, &secret.sealed)
                .map_err(|error| format!("database {database_id}: {error}"))?;
            runner.sql_secret(
                &plan::database_password_upsert_sql(&name, &password),
                &password,
            )?;
        } else {
            runner.sql(&plan::database_password_drop_sql(&name))?;
        }
    }
    Ok(())
}

fn write_authorized_keys(
    config: &config::Config,
    runner: &Runner,
    store: &store::Store,
    user: &store::User,
) -> Result<(), String> {
    trusted_directory(&config.authorized_keys_dir, !cfg!(test))?;
    let directory = Dir::open(&config.authorized_keys_dir)?;
    let keys = store
        .user_keys(user.id)
        .map_err(|error| error.to_string())?;
    let mut content = String::new();
    for key in keys {
        let parsed = keys::parse_public_key(&key.public_key)
            .map_err(|error| format!("user key {}: {error}", key.id))?;
        if parsed.fingerprint != key.fingerprint {
            return Err(format!(
                "user key {} fingerprint does not match its public key",
                key.id
            ));
        }
        content.push_str(&parsed.canonical);
        content.push('\n');
    }
    let owner = if runner.is_mock() { None } else { Some((0, 0)) };
    directory.write(
        &names::unix_user(&user.username),
        content.as_bytes(),
        0o644,
        owner,
    )
}

fn remove_authorized_keys(config: &config::Config, username: &str) -> Result<(), String> {
    match fs::symlink_metadata(&config.authorized_keys_dir) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => {
            return Err(format!(
                "{} is not a directory",
                config.authorized_keys_dir.display()
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("{}: {error}", config.authorized_keys_dir.display())),
    }
    let directory = Dir::open(&config.authorized_keys_dir)?;
    directory.remove_file(&names::unix_user(username))
}

fn sync_sshd(
    config: &config::Config,
    store: &store::Store,
    runner: &mut Runner,
) -> Result<bool, String> {
    let usernames: Vec<String> = store
        .users()
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|user| !matches!(user.state.as_str(), "deleted" | "deleting"))
        .map(|user| user.username)
        .collect();
    let content = plan::sshd_config(&usernames, config)?;
    let current = fs::read_to_string(&config.sshd_config).unwrap_or_default();
    if current == content {
        return Ok(false);
    }
    let parent = config
        .sshd_config
        .parent()
        .ok_or("sshd config path has no parent")?;
    if !parent.is_dir() {
        return Err(format!(
            "sshd config directory {} is missing",
            parent.display()
        ));
    }
    trusted_directory(parent, !cfg!(test))?;
    let temporary = PathBuf::from(format!("{}.tmp", config.sshd_config.display()));
    fs::write(&temporary, content.as_bytes())
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(0o644))
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::rename(&temporary, &config.sshd_config)
        .map_err(|error| format!("{}: {error}", config.sshd_config.display()))?;
    if let Err(error) = runner.exec(&config.sshd_bin, &["-t".into()]) {
        if current.is_empty() {
            let _ = fs::remove_file(&config.sshd_config);
        } else {
            let _ = fs::write(&config.sshd_config, current);
        }
        return Err(error);
    }
    runner.exec("systemctl", &["reload".into(), config.sshd_service.clone()])?;
    Ok(true)
}

fn disable_files(runner: &mut Runner, username: &str) {
    runner.exec_ok(
        "systemctl",
        &[
            "disable".into(),
            "--now".into(),
            names::files_socket_unit(username),
        ],
    );
    runner.exec_ok(
        "systemctl",
        &["stop".into(), names::files_proxy_service(username)],
    );
    runner.exec_ok(
        "systemctl",
        &[
            "disable".into(),
            "--now".into(),
            names::dufs_service(username),
        ],
    );
}

fn delete(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    user: &store::User,
    root: &Path,
) -> Result<(), String> {
    runner.crontab_remove(&names::unix_user(&user.username));
    disable_files(runner, &user.username);
    remove_authorized_keys(config, &user.username)?;

    remove_all_pools(config, runner, &user.username)?;

    let database_rows = store
        .user_databases(user.id)
        .map_err(|error| error.to_string())?;
    for database in &database_rows {
        let name = databases::validate_stored_name(&user.username, &database.name)
            .map_err(|error| format!("database {}: {error}", database.id))?;
        runner.sql(&plan::database_password_drop_sql(&name))?;
        runner.sql(&plan::database_drop_sql(&name))?;
    }
    store
        .remove_user_databases(user.id)
        .map_err(|error| error.to_string())?;
    runner.sql(&plan::database_account_drop_sql(&user.username))?;

    let tree = root.to_path_buf();
    if tree.exists() {
        let trash = config.user_root.join(".trash");
        fs::create_dir_all(&trash).map_err(|error| format!("{}: {error}", trash.display()))?;
        fs::set_permissions(&trash, fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("{}: {error}", trash.display()))?;
        let destination = trash.join(&user.username);
        if destination.exists() {
            fs::remove_dir_all(&destination)
                .map_err(|error| format!("{}: {error}", destination.display()))?;
        }
        fs::rename(&tree, &destination).map_err(|error| format!("{}: {error}", tree.display()))?;
    }

    remove_run_dir(config, &user.username)?;
    let now = now();
    audit(store, Some(user.id), "helper.delete", "", now)?;
    store
        .set_state(user.id, hosting::State::Deleted, now)
        .map_err(|error| error.to_string())
}

/// Remove users whose retention period expired.
fn purge(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
) -> Result<(), String> {
    let expired = store
        .expired(now(), config.retention_days)
        .map_err(|error| error.to_string())?;
    for user in expired {
        let trash = config.user_root.join(".trash").join(&user.username);
        if trash.exists() {
            if let Err(error) = fs::remove_dir_all(&trash) {
                eprintln!("user {}: purge {}: {error}", user.id, trash.display());
                continue;
            }
        }
        let unix_name = names::unix_user(&user.username);
        runner.crontab_remove(&unix_name);
        remove_authorized_keys(config, &user.username)?;
        let database_rows = store
            .user_databases(user.id)
            .map_err(|error| error.to_string())?;
        for database in &database_rows {
            if let Ok(name) = databases::validate_stored_name(&user.username, &database.name) {
                runner.sql(&plan::database_password_drop_sql(&name))?;
                runner.sql(&plan::database_drop_sql(&name))?;
            }
        }
        runner.sql(&plan::database_account_drop_sql(&user.username))?;
        store
            .remove_user_databases(user.id)
            .map_err(|error| error.to_string())?;
        if runner
            .output("getent", &["passwd".into(), unix_name.clone()])?
            .is_some()
        {
            runner.exec("userdel", std::slice::from_ref(&unix_name))?;
        }
        if runner
            .output("getent", &["group".into(), unix_name.clone()])?
            .is_some()
        {
            runner.exec("groupdel", std::slice::from_ref(&unix_name))?;
        }
        let now = now();
        audit(store, Some(user.id), "helper.purge", "", now)?;
        store.remove(user.id).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

/// Effective uid, read from `/proc/self/status` to avoid `unsafe` libc calls.
fn effective_uid_is_root() -> bool {
    let status = match fs::read_to_string("/proc/self/status") {
        Ok(status) => status,
        Err(_) => return false,
    };
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            let mut fields = rest.split_whitespace();
            let _real = fields.next();
            return fields.next() == Some("0");
        }
    }
    false
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
