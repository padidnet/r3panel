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
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

mod verified;

use r3panel::{config, domains, map, names, plan, queue, quota, store, tenants, txt};

const USAGE: &str = "\
r3panel-helper <command>

Commands:
  reconcile   converge tenants named in the queue, then purge expired ones
  purge       remove tenants whose retention period expired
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

    let config = config::Config::load(&config_path).map_err(|error| error.to_string())?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database).map_err(|error| error.to_string())?;
    store.migrate().map_err(|error| error.to_string())?;
    let mut runner = Runner::root(&config.mysql_bin);

    match command.as_str() {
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
    log: Vec<String>,
}

impl Runner {
    fn root(mysql: &str) -> Self {
        Self {
            mock: false,
            mock_output: None,
            mysql: mysql.to_string(),
            log: Vec::new(),
        }
    }

    #[cfg(test)]
    fn mock() -> Self {
        Self {
            mock: true,
            mock_output: None,
            mysql: "mysql".to_string(),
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
        self.log.push(format!("mysql << {sql}"));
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
}

/// Drain the queue, converge every requested tenant, then purge expired ones.
fn reconcile(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
) -> Result<(), String> {
    let mut verified = verified::Verified::open(&config.verified_db)?;
    let ids = queue::pending(&config.run_dir).map_err(|error| error.to_string())?;
    let mut routing_changed = false;
    for id in ids {
        let tenant = store.tenant(id).map_err(|error| error.to_string())?;
        if let Some(tenant) = tenant {
            match converge(config, store, runner, &tenant) {
                Ok(changed) => routing_changed |= changed,
                Err(error) => {
                    eprintln!("tenant {id}: {error}");
                    let _ = store.set_state(id, tenants::State::Error, now());
                }
            }
        }
        queue::remove(&config.run_dir, id).map_err(|error| error.to_string())?;
    }
    verify_domains(config, store, runner, &mut verified)?;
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
    tenant: &store::Tenant,
) -> Result<bool, String> {
    match tenant.state.as_str() {
        "starting" | "running" => {
            provision(config, store, runner, tenant)?;
            Ok(true)
        }
        "stopping" | "stopped" => {
            disable_timer(runner, tenant.id);
            remove_ready(config, tenant)?;
            remove_pool(config, runner, tenant)?;
            if tenant.state == "stopping" {
                store
                    .set_state(tenant.id, tenants::State::Stopped, now())
                    .map_err(|error| error.to_string())?;
            }
            Ok(true)
        }
        "deleting" => {
            delete(config, store, runner, tenant)?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn provision(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    tenant: &store::Tenant,
) -> Result<(), String> {
    remove_ready(config, tenant)?;
    ensure_user(runner, tenant)?;
    ensure_tree(runner, tenant)?;
    ensure_run_dir(config, runner, tenant)?;
    ensure_quota(config, runner, tenant)?;
    runner.sql(&plan::database_sql(
        tenant.id,
        &config.db_charset,
        &config.db_collation,
    ))?;
    write_pool(config, tenant)?;
    validate_and_reload_fpm(config, runner, tenant)?;
    write_ready(config, tenant)?;
    write_cron_wrapper(config, runner, tenant)?;
    runner.exec(
        "systemctl",
        &[
            "enable".into(),
            "--now".into(),
            names::cron_timer(tenant.id),
        ],
    )?;
    store
        .set_state(tenant.id, tenants::State::Running, now())
        .map_err(|error| error.to_string())
}

fn ensure_user(runner: &mut Runner, tenant: &store::Tenant) -> Result<(), String> {
    let user = names::unix_user(tenant.id);
    let entry = runner.output("getent", &["passwd".into(), user.clone()])?;
    if entry.is_some() {
        return Ok(());
    }
    runner.exec(
        "groupadd",
        &[
            "--system".into(),
            "--gid".into(),
            tenant.id.to_string(),
            user.clone(),
        ],
    )?;
    runner.exec(
        "useradd",
        &[
            "--system".into(),
            "--uid".into(),
            tenant.id.to_string(),
            "--gid".into(),
            tenant.id.to_string(),
            "--home-dir".into(),
            tenant.root.clone(),
            "--no-create-home".into(),
            "--shell".into(),
            "/usr/sbin/nologin".into(),
            user,
        ],
    )
}

fn ensure_run_dir(
    config: &config::Config,
    runner: &mut Runner,
    tenant: &store::Tenant,
) -> Result<(), String> {
    let user = names::unix_user(tenant.id);
    runner.exec(
        "install",
        &[
            "-d".into(),
            "-o".into(),
            user,
            "-g".into(),
            names::WEB_GROUP.into(),
            "-m".into(),
            "0750".into(),
            names::run_dir(&config.run_dir, tenant.id)
                .display()
                .to_string(),
        ],
    )
}

fn ensure_tree(runner: &mut Runner, tenant: &store::Tenant) -> Result<(), String> {
    let user = names::unix_user(tenant.id);
    for (path, group, mode) in [
        (tenant.root.clone(), names::WEB_GROUP, "2750"),
        (format!("{}/tmp", tenant.root), user.as_str(), "0700"),
    ] {
        runner.exec(
            "install",
            &[
                "-d".into(),
                "-o".into(),
                user.clone(),
                "-g".into(),
                group.into(),
                "-m".into(),
                mode.into(),
                path,
            ],
        )?;
    }
    Ok(())
}

fn ensure_quota(
    config: &config::Config,
    runner: &mut Runner,
    tenant: &store::Tenant,
) -> Result<(), String> {
    if tenant.quota_mb == 0 || config.quota_backend == "none" {
        return Ok(());
    }
    let mount = &config.tenant_root;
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
    let quota = quota::validate(tenant.quota_mb).map_err(|error| error.to_string())?;
    for command in plan::quota_commands(backend, mount, Path::new(&tenant.root), tenant.id, quota) {
        let (program, args) = command.split_first().ok_or("empty quota command")?;
        runner.exec(program, args)?;
    }
    Ok(())
}

fn write_pool(config: &config::Config, tenant: &store::Tenant) -> Result<(), String> {
    let path = plan::pool_path(config, &tenant.php, tenant.id);
    let directory = path.parent().ok_or("pool path has no parent")?;
    if !directory.is_dir() {
        return Err(format!("pool directory {} is missing", directory.display()));
    }
    let content = plan::pool_config(tenant, config);
    let temporary = path.with_extension("conf.tmp");
    fs::write(&temporary, content.as_bytes())
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(0o644))
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::rename(&temporary, &path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(())
}

fn validate_and_reload_fpm(
    config: &config::Config,
    runner: &mut Runner,
    tenant: &store::Tenant,
) -> Result<(), String> {
    let binary = config.php_fpm_bin.replace("{version}", &tenant.php);
    let service = config.php_fpm_service.replace("{version}", &tenant.php);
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
            if entry.tenant_id == domain.tenant_id && entry.token == domain.token {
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
                    verified.upsert_success(&domain.host, domain.tenant_id, &domain.token, now)?;
                    store
                        .mark_verified(&domain.host, now)
                        .map_err(|error| error.to_string())?;
                } else {
                    let failed_at = verified.mark_failure(&domain.host, now)?;
                    let elapsed = now.saturating_sub(failed_at);
                    if elapsed >= grace_secs {
                        verified.remove(&domain.host)?;
                        store
                            .mark_checked(&domain.host, now)
                            .map_err(|error| error.to_string())?;
                        eprintln!(
                            "revalidation expired for {}; removed from routing",
                            domain.host
                        );
                    } else {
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
            verified.remove(&domain.host)?;
        }

        if let Some(checked) = domain.checked_at {
            if now.saturating_sub(checked) < config.domain_verify_interval {
                continue;
            }
        }
        if txt_record_matches(config, runner, &domain) {
            verified.upsert_success(&domain.host, domain.tenant_id, &domain.token, now)?;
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
    let mut rows = Vec::new();
    for domain in store.domains().map_err(|error| error.to_string())? {
        if let Some(entry) = verified.get(&domain.host)? {
            if entry.tenant_id == domain.tenant_id && entry.token == domain.token {
                rows.push((domain.host, domain.tenant_id));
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

fn write_ready(config: &config::Config, tenant: &store::Tenant) -> Result<(), String> {
    let path = names::ready(&config.run_dir, tenant.id);
    fs::write(&path, b"").map_err(|error| format!("{}: {error}", path.display()))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(())
}

fn remove_ready(config: &config::Config, tenant: &store::Tenant) -> Result<(), String> {
    let path = names::ready(&config.run_dir, tenant.id);
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn remove_run_dir(config: &config::Config, id: i64) -> Result<(), String> {
    let path = names::run_dir(&config.run_dir, id);
    if path.exists() {
        fs::remove_dir_all(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(())
}

fn write_cron_wrapper(
    config: &config::Config,
    runner: &mut Runner,
    tenant: &store::Tenant,
) -> Result<(), String> {
    let path = names::run_dir(&config.run_dir, tenant.id).join("cron");
    let php = config.php_cli_bin.replace("{version}", &tenant.php);
    let user = names::unix_user(tenant.id);
    let script = format!(
        "#!/bin/sh\nset -eu\n[ -f \"{root}/cron.php\" ] || exit 0\nexec {php} \"{root}/cron.php\"\n",
        root = tenant.root
    );
    fs::write(&path, script).map_err(|error| format!("{}: {error}", path.display()))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o750))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    runner.exec(
        "chown",
        &[format!("{user}:{user}"), path.display().to_string()],
    )?;
    Ok(())
}

fn remove_pool(
    config: &config::Config,
    runner: &mut Runner,
    tenant: &store::Tenant,
) -> Result<(), String> {
    let pool = plan::pool_path(config, &tenant.php, tenant.id);
    if pool.exists() {
        fs::remove_file(&pool).map_err(|error| format!("{}: {error}", pool.display()))?;
        validate_and_reload_fpm(config, runner, tenant)?;
    }
    Ok(())
}

fn disable_timer(runner: &mut Runner, id: i64) {
    runner.exec_ok(
        "systemctl",
        &["disable".into(), "--now".into(), names::cron_timer(id)],
    );
}

fn delete(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    tenant: &store::Tenant,
) -> Result<(), String> {
    disable_timer(runner, tenant.id);

    let pool = plan::pool_path(config, &tenant.php, tenant.id);
    if pool.exists() {
        fs::remove_file(&pool).map_err(|error| format!("{}: {error}", pool.display()))?;
        validate_and_reload_fpm(config, runner, tenant)?;
    }

    let tree = PathBuf::from(&tenant.root);
    if tree.exists() {
        let trash = config.tenant_root.join(".trash");
        fs::create_dir_all(&trash).map_err(|error| format!("{}: {error}", trash.display()))?;
        fs::set_permissions(&trash, fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("{}: {error}", trash.display()))?;
        let destination = trash.join(tenant.id.to_string());
        if destination.exists() {
            fs::remove_dir_all(&destination)
                .map_err(|error| format!("{}: {error}", destination.display()))?;
        }
        fs::rename(&tree, &destination).map_err(|error| format!("{}: {error}", tree.display()))?;
    }

    runner.sql(&plan::database_drop_sql(tenant.id))?;
    remove_run_dir(config, tenant.id)?;
    store
        .set_state(tenant.id, tenants::State::Deleted, now())
        .map_err(|error| error.to_string())
}

/// Remove tenants whose retention period expired.
fn purge(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
) -> Result<(), String> {
    let expired = store
        .expired(now(), config.retention_days)
        .map_err(|error| error.to_string())?;
    for tenant in expired {
        let trash = config
            .tenant_root
            .join(".trash")
            .join(tenant.id.to_string());
        if trash.exists() {
            if let Err(error) = fs::remove_dir_all(&trash) {
                eprintln!("tenant {}: purge {}: {error}", tenant.id, trash.display());
                continue;
            }
        }
        runner.sql(&plan::database_drop_sql(tenant.id))?;
        let user = names::unix_user(tenant.id);
        if runner
            .output("getent", &["passwd".into(), user.clone()])?
            .is_some()
        {
            runner.exec("userdel", std::slice::from_ref(&user))?;
        }
        if runner
            .output("getent", &["group".into(), user.clone()])?
            .is_some()
        {
            runner.exec("groupdel", std::slice::from_ref(&user))?;
        }
        store.remove(tenant.id).map_err(|error| error.to_string())?;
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
