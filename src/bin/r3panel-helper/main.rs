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

use r3panel::{config, domains, keys, map, names, plan, queue, quota, store, tenants, txt};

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

    safe_fs::require_supported()?;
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
    tenant: &store::Tenant,
) -> Result<bool, String> {
    let root = derived_root(config, tenant)?;
    match tenant.state.as_str() {
        "starting" | "running" => {
            provision(config, store, runner, tenant, &root)?;
            Ok(true)
        }
        "stopping" | "stopped" => {
            disable_timer(runner, tenant.id);
            remove_ready(config, tenant)?;
            remove_pool(config, runner, tenant)?;
            write_authorized_keys(config, runner, store, tenant)?;
            if tenant.state == "stopping" {
                let now = now();
                audit(store, Some(tenant.id), "helper.stop", "", now)?;
                store
                    .set_state(tenant.id, tenants::State::Stopped, now)
                    .map_err(|error| error.to_string())?;
            }
            Ok(true)
        }
        "deleting" => {
            delete(config, store, runner, tenant, &root)?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn derived_root(config: &config::Config, tenant: &store::Tenant) -> Result<PathBuf, String> {
    let root = names::tree(&config.tenant_root, tenant.id);
    if Path::new(&tenant.root) != root.as_path() {
        return Err(format!(
            "tenant {} root {} does not match derived {}",
            tenant.id,
            tenant.root,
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
    tenant: &store::Tenant,
    root: &Path,
) -> Result<(), String> {
    let web_gid = if runner.is_mock() {
        None
    } else {
        Some(runner.group_gid(names::WEB_GROUP)?)
    };
    remove_ready(config, tenant)?;
    ensure_user(runner, tenant, root)?;
    ensure_tree(config, tenant, web_gid)?;
    ensure_run_dir(config, tenant, web_gid)?;
    ensure_quota(config, runner, tenant, root)?;
    runner.sql(&plan::database_sql(
        tenant.id,
        &config.db_charset,
        &config.db_collation,
    ))?;
    write_pool(config, tenant)?;
    validate_and_reload_fpm(config, runner, tenant)?;
    write_authorized_keys(config, runner, store, tenant)?;
    write_ready(config, tenant)?;
    write_cron_wrapper(config, runner, tenant, root)?;
    runner.exec(
        "systemctl",
        &[
            "enable".into(),
            "--now".into(),
            names::cron_timer(tenant.id),
        ],
    )?;
    runner.exec(
        "systemctl",
        &[
            "enable".into(),
            "--now".into(),
            names::dufs_service(tenant.id),
        ],
    )?;
    runner.exec(
        "systemctl",
        &[
            "enable".into(),
            "--now".into(),
            names::files_socket_unit(tenant.id),
        ],
    )?;
    let now = now();
    audit(store, Some(tenant.id), "helper.provision", "", now)?;
    store
        .set_state(tenant.id, tenants::State::Running, now)
        .map_err(|error| error.to_string())
}

fn ensure_user(runner: &mut Runner, tenant: &store::Tenant, root: &Path) -> Result<(), String> {
    let user = names::unix_user(tenant.id);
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
        if uid != tenant.id as u32 || gid != tenant.id as u32 {
            return Err(format!(
                "existing account {user} has uid/gid {uid}/{gid}, expected {0}/{0}",
                tenant.id
            ));
        }
        return unlock_ssh_account(runner, &user);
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
    tenant: &store::Tenant,
    web_gid: Option<u32>,
) -> Result<(), String> {
    let run = Dir::open(&config.run_dir)?;
    let owner = web_gid.map(|gid| (tenant.id as u32, gid));
    let mode = if web_gid.is_some() { 0o510 } else { 0o750 };
    let dir = run.ensure_child(&tenant.id.to_string(), mode, owner)?;
    let backend_owner = web_gid.map(|_| (tenant.id as u32, tenant.id as u32));
    dir.ensure_child("dufs", 0o700, backend_owner)?;
    Ok(())
}

fn ensure_tree(
    config: &config::Config,
    tenant: &store::Tenant,
    web_gid: Option<u32>,
) -> Result<(), String> {
    let anchor = Dir::open(&config.tenant_root)?;
    let tree_owner = web_gid.map(|gid| (tenant.id as u32, gid));
    let tree_mode = if web_gid.is_some() { 0o2750 } else { 0o750 };
    let tree = anchor.ensure_child(&tenant.id.to_string(), tree_mode, tree_owner)?;
    let tmp_owner = web_gid.map(|_| (tenant.id as u32, tenant.id as u32));
    tree.ensure_child("tmp", 0o700, tmp_owner)?;
    Ok(())
}

fn ensure_quota(
    config: &config::Config,
    runner: &mut Runner,
    tenant: &store::Tenant,
    root: &Path,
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
    for command in plan::quota_commands(backend, mount, root, tenant.id, quota) {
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
    trusted_directory(directory, !cfg!(test))?;
    let content = plan::pool_config(tenant, config);
    let temporary = path.with_extension("conf.tmp");
    fs::write(&temporary, content.as_bytes())
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(0o644))
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::rename(&temporary, &path).map_err(|error| format!("{}: {error}", path.display()))?;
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
                    if domain.status != "verified" {
                        audit(
                            store,
                            Some(domain.tenant_id),
                            "domain.verified",
                            &domain.host,
                            now,
                        )?;
                    }
                    verified.upsert_success(&domain.host, domain.tenant_id, &domain.token, now)?;
                    store
                        .mark_verified(&domain.host, now)
                        .map_err(|error| error.to_string())?;
                } else {
                    let failed_at = verified.mark_failure(&domain.host, now)?;
                    let elapsed = now.saturating_sub(failed_at);
                    if elapsed >= grace_secs {
                        audit(
                            store,
                            Some(domain.tenant_id),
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
                                Some(domain.tenant_id),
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
                Some(domain.tenant_id),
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
                    Some(domain.tenant_id),
                    "domain.verified",
                    &domain.host,
                    now,
                )?;
            }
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
    trusted_directory(
        config.nginx_map.parent().ok_or("map path has no parent")?,
        !cfg!(test),
    )?;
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
    let run = Dir::open(&config.run_dir)?;
    let dir = run.child(&tenant.id.to_string())?;
    dir.write("ready", b"", 0o644, None)
}

fn remove_ready(config: &config::Config, tenant: &store::Tenant) -> Result<(), String> {
    let run = Dir::open(&config.run_dir)?;
    run.remove_in_child(&tenant.id.to_string(), "ready")
}

fn remove_run_dir(config: &config::Config, id: i64) -> Result<(), String> {
    let run = Dir::open(&config.run_dir)?;
    run.remove_tree(&id.to_string())
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn write_cron_wrapper(
    config: &config::Config,
    runner: &mut Runner,
    tenant: &store::Tenant,
    root: &Path,
) -> Result<(), String> {
    let run = Dir::open(&config.run_dir)?;
    let dir = run.child(&tenant.id.to_string())?;
    let cron = shell_quote(&format!("{}/cron.php", root.display()));
    let php = shell_quote(&config.php_cli_bin.replace("{version}", &tenant.php));
    let script = format!(
        "#!/bin/sh\nset -eu\ncron={cron}\n[ -f \"$cron\" ] || exit 0\nexec {php} \"$cron\"\n"
    );
    let owner = if runner.is_mock() {
        None
    } else {
        Some((tenant.id as u32, tenant.id as u32))
    };
    dir.write("cron", script.as_bytes(), 0o750, owner)
}

fn write_authorized_keys(
    config: &config::Config,
    runner: &Runner,
    store: &store::Store,
    tenant: &store::Tenant,
) -> Result<(), String> {
    trusted_directory(&config.authorized_keys_dir, !cfg!(test))?;
    let directory = Dir::open(&config.authorized_keys_dir)?;
    let keys = store
        .tenant_keys(tenant.id)
        .map_err(|error| error.to_string())?;
    let mut content = String::new();
    for key in keys {
        // The panel database is untrusted input to the root helper: re-validate
        // every public-key line and its fingerprint before writing.
        let parsed = keys::parse_public_key(&key.public_key)
            .map_err(|error| format!("tenant key {}: {error}", key.id))?;
        if parsed.fingerprint != key.fingerprint {
            return Err(format!(
                "tenant key {} fingerprint does not match its public key",
                key.id
            ));
        }
        content.push_str(&parsed.canonical);
        content.push('\n');
    }
    let owner = if runner.is_mock() { None } else { Some((0, 0)) };
    directory.write(
        &names::unix_user(tenant.id),
        content.as_bytes(),
        0o644,
        owner,
    )
}

fn remove_authorized_keys(config: &config::Config, id: i64) -> Result<(), String> {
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
    directory.remove_file(&names::unix_user(id))
}

fn sync_sshd(
    config: &config::Config,
    store: &store::Store,
    runner: &mut Runner,
) -> Result<bool, String> {
    let ids: Vec<i64> = store
        .tenants()
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|tenant| !matches!(tenant.state.as_str(), "deleted" | "deleting"))
        .map(|tenant| tenant.id)
        .collect();
    let content = plan::sshd_config(&ids, config)?;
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
        let previous = if current.is_empty() {
            None
        } else {
            Some(current)
        };
        if let Some(previous) = previous {
            let _ = fs::write(&config.sshd_config, previous);
        } else {
            let _ = fs::remove_file(&config.sshd_config);
        }
        return Err(error);
    }
    runner.exec("systemctl", &["reload".into(), config.sshd_service.clone()])?;
    Ok(true)
}

fn disable_files(runner: &mut Runner, id: i64) {
    runner.exec_ok(
        "systemctl",
        &[
            "disable".into(),
            "--now".into(),
            names::files_socket_unit(id),
        ],
    );
    runner.exec_ok(
        "systemctl",
        &["stop".into(), names::files_proxy_service(id)],
    );
    runner.exec_ok(
        "systemctl",
        &["disable".into(), "--now".into(), names::dufs_service(id)],
    );
}

fn remove_pool(
    config: &config::Config,
    runner: &mut Runner,
    tenant: &store::Tenant,
) -> Result<(), String> {
    let pool = plan::pool_path(config, &tenant.php, tenant.id);
    if pool.exists() {
        trusted_directory(pool.parent().ok_or("pool path has no parent")?, !cfg!(test))?;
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
    root: &Path,
) -> Result<(), String> {
    disable_timer(runner, tenant.id);
    disable_files(runner, tenant.id);
    remove_authorized_keys(config, tenant.id)?;

    remove_pool(config, runner, tenant)?;

    let tree = root.to_path_buf();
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
    let now = now();
    audit(store, Some(tenant.id), "helper.delete", "", now)?;
    store
        .set_state(tenant.id, tenants::State::Deleted, now)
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
        remove_authorized_keys(config, tenant.id)?;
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
        let now = now();
        audit(store, Some(tenant.id), "helper.purge", "", now)?;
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
