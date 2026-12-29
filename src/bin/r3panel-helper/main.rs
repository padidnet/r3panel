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
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use serde_json::{json, Value};

#[path = "bandwidth.rs"]
mod bandwidth_tally;
mod safe_fs;
mod verified;

use safe_fs::Dir;

use r3panel::{
    apps, auth, backups, config, control, cron, databases, domains, files, hosting, keys, map,
    names, os_password, packages, php, plan, queue, quota, rewrites, secrets, store, tls, txt,
    update_job, usage,
};

const UPDATE_BIN: &str = "/usr/local/sbin/r3panel-update";

const USAGE: &str = "\
r3panel-helper <command>

Commands:
  boot        recreate per-user runtime directories/readiness before nginx/fpm
  reconcile   converge users named in the queue, run a pending update check
              and update job, then purge expired ones
  drain       converge the user queue once without update handling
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
    let mut runner = Runner::root(
        &config.mysql_bin,
        &config.mysqldump_bin,
        &config.crontab_bin,
        &config.chpasswd_bin,
    );

    let started_at = now();
    if command == "reconcile" {
        let reconcile_result = reconcile(&config, &mut store, &mut runner);
        if reconcile_result.is_ok() {
            control::recover_stale_update_check(&mut store, now())
                .map_err(|error| error.to_string())?;
            if claim_update_check(&config, &mut store)?.is_some() {
                run_update_check(&config, &mut store)?;
            }
            if let Some(job) = claim_update_job(&config, &mut store)? {
                drop(store);
                drop(runner);
                return run_update_job(&config, &job);
            }
        }
        let finished_at = now();
        let ok = reconcile_result.is_ok();
        let error = reconcile_result.as_ref().err().cloned().unwrap_or_default();
        if let Err(record_error) = store.record_helper_run(started_at, finished_at, ok, &error) {
            eprintln!("r3panel-helper: failed to record helper state: {record_error}");
        }
        return reconcile_result;
    }
    let command_result = match command.as_str() {
        "boot" => boot(&config, &store, &mut runner),
        "drain" => reconcile(&config, &mut store, &mut runner),
        "purge" => purge(&config, &mut store, &mut runner),
        other => Err(format!("unknown command `{other}`")),
    };
    let finished_at = now();
    let ok = command_result.is_ok();
    let error = command_result.as_ref().err().cloned().unwrap_or_default();
    if let Err(record_error) = store.record_helper_run(started_at, finished_at, ok, &error) {
        eprintln!("r3panel-helper: failed to record helper state: {record_error}");
    }
    command_result
}

/// Claim the pending update job named by the queue marker. The marker has no
/// command payload; target version and state come from SQLite.
fn claim_update_job(
    config: &config::Config,
    store: &mut store::Store,
) -> Result<Option<store::UpdateJob>, String> {
    if !queue::update_requested(&config.run_dir).map_err(|error| error.to_string())? {
        return Ok(None);
    }
    let Some(job) = store
        .active_update_job()
        .map_err(|error| error.to_string())?
    else {
        queue::remove_update_request(&config.run_dir)
            .map_err(|error| format!("remove stale update marker: {error}"))?;
        return Ok(None);
    };
    let version = update_job::validate_version(&job.target_version)?;
    let started = now();
    let Some(claimed) = store
        .claim_update_job(job.id, started)
        .map_err(|error| error.to_string())?
    else {
        queue::remove_update_request(&config.run_dir)
            .map_err(|error| format!("remove stale update marker: {error}"))?;
        return Ok(None);
    };
    if let Err(error) = store.audit(
        None,
        None,
        "update.helper.start",
        &format!("job {} version {version}", job.id),
        started,
    ) {
        let detail = update_job::single_line(&error.to_string(), update_job::MAX_ERROR_LEN);
        return match control::fail_update_job(
            store,
            config,
            &job,
            "claim_failed",
            &detail,
            started,
            true,
            true,
        ) {
            Ok(()) => Err(detail),
            Err(cleanup) => Err(format!("{detail}; cleanup: {cleanup}")),
        };
    }
    queue::remove_update_request(&config.run_dir)
        .map_err(|error| format!("remove update marker: {error}"))?;
    Ok(Some(claimed))
}

/// Claim the pending latest-version check named by its empty marker.
fn claim_update_check(
    config: &config::Config,
    store: &mut store::Store,
) -> Result<Option<store::UpdateCheck>, String> {
    if !queue::update_check_requested(&config.run_dir).map_err(|error| error.to_string())? {
        return Ok(None);
    }
    let started = now();
    let Some(claimed) = store
        .claim_update_check(started)
        .map_err(|error| error.to_string())?
    else {
        queue::remove_update_check_request(&config.run_dir)
            .map_err(|error| format!("remove stale update-check marker: {error}"))?;
        return Ok(None);
    };
    if let Err(error) = store.audit(
        None,
        None,
        "update.check.start",
        "latest release check",
        started,
    ) {
        let detail = update_job::single_line(&error.to_string(), update_job::MAX_ERROR_LEN);
        return match control::fail_update_check(store, config, &detail, started) {
            Ok(_) => Err(detail),
            Err(cleanup) => Err(format!("{detail}; cleanup: {cleanup}")),
        };
    }
    if let Err(error) = queue::remove_update_check_request(&config.run_dir) {
        let detail = update_job::single_line(
            &format!("remove update-check marker: {error}"),
            update_job::MAX_ERROR_LEN,
        );
        let _ = control::fail_update_check(store, config, &detail, started);
        return Err(detail);
    }
    Ok(Some(claimed))
}

fn update_check_failure_detail(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let raw = if !stderr.trim().is_empty() {
        stderr.trim()
    } else if !stdout.trim().is_empty() {
        stdout.trim()
    } else {
        return format!("update worker exited with {}", output.status);
    };
    update_job::single_line(raw, update_job::MAX_ERROR_LEN)
}

/// Run the fixed latest-version check worker and record its result.
fn run_update_check(config: &config::Config, store: &mut store::Store) -> Result<(), String> {
    match Command::new(UPDATE_BIN).arg("--check-latest").output() {
        Ok(output) if output.status.success() => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let candidate = stdout
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or("");
            match update_job::validate_version(candidate) {
                Ok(version) => {
                    control::complete_update_check(store, config, &version, now())
                        .map_err(|error| error.to_string())?;
                }
                Err(_) => {
                    let detail = format!(
                        "update worker returned an invalid latest version: {}",
                        update_job::single_line(&stdout, 128)
                    );
                    control::fail_update_check(store, config, &detail, now())
                        .map_err(|error| error.to_string())?;
                }
            }
        }
        Ok(output) => {
            let detail = update_check_failure_detail(&output);
            control::fail_update_check(store, config, &detail, now())
                .map_err(|error| error.to_string())?;
        }
        Err(error) => {
            let detail = format!("could not launch updater: {error}");
            control::fail_update_check(store, config, &detail, now())
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn run_update_job(config: &config::Config, job: &store::UpdateJob) -> Result<(), String> {
    let status = Command::new(UPDATE_BIN)
        .arg("--helper-job")
        .arg(job.id.to_string())
        .arg("--version")
        .arg(&job.target_version)
        .status();
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => {
            let detail = format!("update worker exited with {status}");
            record_orphaned_update_failure(config, job, "worker_failed", &detail)?;
            Err(format!("update job {}: {detail}", job.id))
        }
        Err(error) => {
            let detail = format!("could not launch updater: {error}");
            record_orphaned_update_failure(config, job, "spawn_failed", &detail)?;
            Err(format!("update job {}: {detail}", job.id))
        }
    }
}

/// Record a failed state only when the worker did not already finish the job.
/// This fallback runs without an open long-lived handle because an update may
/// have migrated or restored the state database.
fn record_orphaned_update_failure(
    config: &config::Config,
    job: &store::UpdateJob,
    stage: &str,
    error: &str,
) -> Result<(), String> {
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)
        .map_err(|error| format!("reopen state to record update failure: {error}"))?;
    control::fail_update_job(&mut store, config, job, stage, error, now(), false, false)
        .map_err(|error| format!("record update failure: {error}"))
}

/// Execute privileged commands. `mock` records commands instead of running
/// them, which lets the reconciler be tested without root.
struct Runner {
    mock: bool,
    mock_output: Option<(String, String)>,
    #[cfg(test)]
    fail_on: Option<String>,
    mysql: String,
    mysqldump: String,
    crontab: String,
    chpasswd: String,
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

    fn root(mysql: &str, mysqldump: &str, crontab: &str, chpasswd: &str) -> Self {
        Self {
            mock: false,
            mock_output: None,
            #[cfg(test)]
            fail_on: None,
            mysql: mysql.to_string(),
            mysqldump: mysqldump.to_string(),
            crontab: crontab.to_string(),
            chpasswd: chpasswd.to_string(),
            log: Vec::new(),
        }
    }

    #[cfg(test)]
    fn mock() -> Self {
        Self {
            mock: true,
            mock_output: None,
            fail_on: None,
            mysql: "mysql".to_string(),
            mysqldump: "mysqldump".to_string(),
            crontab: "crontab".to_string(),
            chpasswd: "chpasswd".to_string(),
            log: Vec::new(),
        }
    }

    fn exec(&mut self, program: &str, args: &[String]) -> Result<(), String> {
        let line = format!("{program} {}", args.join(" "));
        self.log.push(line.clone());
        if self.mock {
            #[cfg(test)]
            if let Some(needle) = &self.fail_on {
                if line.contains(needle) {
                    return Err(format!("mock failure: {line}"));
                }
            }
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

    fn run_capture(&mut self, program: &str, args: &[String]) -> Result<(bool, String), String> {
        let line = format!("{program} {}", args.join(" "));
        self.log.push(line.clone());
        if self.mock {
            #[cfg(test)]
            if let Some(needle) = &self.fail_on {
                if line.contains(needle) {
                    return Ok((false, "mock failure".to_string()));
                }
            }
            return Ok((true, "mock composer deploy ok\n".to_string()));
        }
        let output = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("{program}: {error}"))?;
        let mut combined = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !stderr.is_empty() {
            if !combined.is_empty() && !combined.ends_with('\n') {
                combined.push('\n');
            }
            combined.push_str(&stderr);
        }
        Ok((output.status.success(), combined))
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
        let line = format!("mysql << {logged}");
        self.log.push(line.clone());
        if self.mock {
            #[cfg(test)]
            if let Some(needle) = &self.fail_on {
                if line.contains(needle) {
                    return Err(format!("mock failure: {line}"));
                }
            }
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

    fn mysql_scalar(&mut self, sql: &str) -> Result<String, String> {
        let line = format!("mysql -N -B -e {sql}");
        self.log.push(line.clone());
        if self.mock {
            #[cfg(test)]
            if let Some(needle) = &self.fail_on {
                if line.contains(needle) {
                    return Err(format!("mock failure: {line}"));
                }
            }
            return Ok("0".to_string());
        }
        let output = Command::new(&self.mysql)
            .args(["--protocol=socket", "-uroot", "-N", "-B", "-e", sql])
            .output()
            .map_err(|error| format!("mysql: {error}"))?;
        if !output.status.success() {
            return Err(format!("mysql: exited {}", output.status));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    fn dump_database(&mut self, database: &str, path: &Path) -> Result<(), String> {
        let args = vec![
            "--protocol=socket".to_string(),
            "-uroot".to_string(),
            "--single-transaction".to_string(),
            "--routines".to_string(),
            "--triggers".to_string(),
            "--events".to_string(),
            format!("--result-file={}", path.display()),
            database.to_string(),
        ];
        self.exec(&self.mysqldump.clone(), &args)
    }

    fn sql_file(&mut self, database: Option<&str>, path: &Path) -> Result<(), String> {
        let mut args = vec!["--protocol=socket".to_string(), "-uroot".to_string()];
        if let Some(database) = database {
            args.push(database.to_string());
        }
        let line = format!("mysql {} < {}", args.join(" "), path.display());
        self.log.push(line.clone());
        if self.mock {
            #[cfg(test)]
            if let Some(needle) = &self.fail_on {
                if line.contains(needle) {
                    return Err(format!("mock failure: {line}"));
                }
            }
            return Ok(());
        }
        let input = fs::File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let status = Command::new(&self.mysql)
            .args(&args)
            .stdin(Stdio::from(input))
            .status()
            .map_err(|error| format!("mysql: {error}"))?;
        if !status.success() {
            return Err(format!("mysql: exited {status}"));
        }
        Ok(())
    }

    fn chpasswd(&mut self, user: &str, password: &str) -> Result<(), String> {
        let logged = format!("chpasswd << {user}:<redacted>");
        self.log.push(logged.clone());
        if self.mock {
            #[cfg(test)]
            if let Some(needle) = &self.fail_on {
                if logged.contains(needle) {
                    return Err(format!("mock failure: {logged}"));
                }
            }
            return Ok(());
        }
        let mut child = Command::new(&self.chpasswd)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|error| format!("chpasswd: {error}"))?;
        child
            .stdin
            .as_mut()
            .ok_or("chpasswd: no stdin")?
            .write_all(format!("{user}:{password}\n").as_bytes())
            .map_err(|error| format!("chpasswd: {error}"))?;
        let status = child.wait().map_err(|error| format!("chpasswd: {error}"))?;
        if !status.success() {
            return Err(format!("chpasswd: exited {status}"));
        }
        Ok(())
    }

    fn crontab_remove(&mut self, user: &str) {
        let args = vec!["-u".to_string(), user.to_string(), "-r".to_string()];
        let command = format!("{} {}", self.crontab, args.join(" "));
        self.log.push(command.clone());
        if self.mock {
            return;
        }
        match Command::new(&self.crontab).args(&args).output() {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                if !stderr.contains("no crontab for") {
                    eprintln!(
                        "warning: {command}: exited {}: {}",
                        output.status,
                        stderr.trim()
                    );
                }
            }
            Err(error) => eprintln!("warning: {command}: {error}"),
        }
    }
}

#[derive(Debug, Clone)]
struct RenameDatabase {
    id: i64,
    old_name: String,
    new_name: String,
    password_user: bool,
}

#[derive(Debug, Clone)]
struct RenameManifest {
    user_id: i64,
    old_username: String,
    new_username: String,
    old_root: String,
    new_root: String,
    databases: Vec<RenameDatabase>,
}

impl RenameManifest {
    fn from_job(
        config: &config::Config,
        store: &store::Store,
        job: &store::RenameJob,
    ) -> Result<Self, String> {
        let user = store
            .user(job.user_id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("user {} does not exist", job.user_id))?;
        if user.state != "stopped" {
            return Err("user must be stopped before rename".to_string());
        }
        if user.username != job.old_username {
            return Err(format!(
                "rename job {} expects username {}, found {}",
                job.id, job.old_username, user.username
            ));
        }
        let new_username =
            hosting::validate_username(&job.new_username).map_err(|error| error.to_string())?;
        let old_root = names::home(&config.user_root, &user.username);
        if Path::new(&user.root) != old_root.as_path() {
            return Err(format!(
                "user {} root {} does not match derived {}",
                user.id,
                user.root,
                old_root.display()
            ));
        }
        let new_root = names::home(&config.user_root, &new_username);
        let prefix = format!("{}_", user.username);
        let mut databases = Vec::new();
        for database in store
            .user_databases(user.id)
            .map_err(|error| error.to_string())?
        {
            if database.state != "active" {
                return Err(format!(
                    "database {} {} is not active",
                    database.id, database.name
                ));
            }
            let suffix = database.name.strip_prefix(&prefix).ok_or_else(|| {
                format!(
                    "database {} name {} does not match prefix {}",
                    database.id, database.name, prefix
                )
            })?;
            let new_name = format!("{new_username}_{suffix}");
            if new_name.len() > databases::MAX_NAME {
                return Err(format!(
                    "renamed database {new_name} exceeds {} bytes",
                    databases::MAX_NAME
                ));
            }
            databases.push(RenameDatabase {
                id: database.id,
                old_name: database.name,
                new_name,
                password_user: database.password_user,
            });
        }
        Ok(Self {
            user_id: user.id,
            old_username: user.username,
            new_username,
            old_root: old_root.to_string_lossy().into_owned(),
            new_root: new_root.to_string_lossy().into_owned(),
            databases,
        })
    }

    fn to_json(&self) -> String {
        json!({
            "user_id": self.user_id,
            "old_username": self.old_username,
            "new_username": self.new_username,
            "old_root": self.old_root,
            "new_root": self.new_root,
            "databases": self.databases.iter().map(|database| json!({
                "id": database.id,
                "old_name": database.old_name,
                "new_name": database.new_name,
                "password_user": database.password_user,
            })).collect::<Vec<_>>(),
        })
        .to_string()
    }

    fn from_json(text: &str) -> Result<Self, String> {
        let value: Value =
            serde_json::from_str(text).map_err(|error| format!("manifest: {error}"))?;
        let user_id = value
            .get("user_id")
            .and_then(Value::as_i64)
            .ok_or("manifest: missing user_id")?;
        let text_field = |key: &str| -> Result<String, String> {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("manifest: missing {key}"))
        };
        let old_username = text_field("old_username")?;
        let new_username = text_field("new_username")?;
        let old_root = text_field("old_root")?;
        let new_root = text_field("new_root")?;
        let mut databases = Vec::new();
        for entry in value
            .get("databases")
            .and_then(Value::as_array)
            .ok_or("manifest: missing databases")?
        {
            let id = entry
                .get("id")
                .and_then(Value::as_i64)
                .ok_or("manifest: bad database id")?;
            let old_name = entry
                .get("old_name")
                .and_then(Value::as_str)
                .ok_or("manifest: bad database old_name")?
                .to_string();
            let new_name = entry
                .get("new_name")
                .and_then(Value::as_str)
                .ok_or("manifest: bad database new_name")?
                .to_string();
            let password_user = entry
                .get("password_user")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            databases.push(RenameDatabase {
                id,
                old_name,
                new_name,
                password_user,
            });
        }
        Ok(Self {
            user_id,
            old_username,
            new_username,
            old_root,
            new_root,
            databases,
        })
    }
}

fn root_owner() -> Option<(u32, u32)> {
    if cfg!(test) {
        None
    } else {
        Some((0, 0))
    }
}

fn process_renames(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
) -> Result<bool, String> {
    let jobs = store
        .active_rename_jobs()
        .map_err(|error| error.to_string())?;
    let mut changed = false;
    for job in jobs {
        changed = true;
        match job.status.as_str() {
            "pending" => {
                // execute_rename records its own progress/failure state before
                // returning an error; do not overwrite it with this stale job.
                execute_rename(config, store, runner, &job)?;
            }
            "running" => {
                let manifest = read_manifest(&job.backup_dir)?;
                if job.stage == "state_committed" {
                    if let Err(error) = cleanup_committed_rename(
                        config,
                        store,
                        runner,
                        &manifest,
                        Path::new(&job.backup_dir),
                        job.id,
                    ) {
                        update_rename_job(
                            store,
                            job.id,
                            "running",
                            "state_committed",
                            &job.backup_dir,
                            &format!("cleanup: {error}"),
                            None,
                        )?;
                        return Err(format!("rename job {} cleanup: {error}", job.id));
                    }
                } else {
                    let error = format!(
                        "helper restarted during rename at stage {}; rolling back",
                        job.stage
                    );
                    if let Err(rollback_error) = rollback_rename(config, runner, &manifest) {
                        let message = format!("{error}; rollback failed: {rollback_error}");
                        update_rename_job(
                            store,
                            job.id,
                            "running",
                            &job.stage,
                            &job.backup_dir,
                            &message,
                            None,
                        )?;
                        return Err(message);
                    }
                    update_rename_job(
                        store,
                        job.id,
                        "failed",
                        "rolled_back",
                        &job.backup_dir,
                        &error,
                        Some(now()),
                    )?;
                }
            }
            other => return Err(format!("rename job {} has unknown status {other}", job.id)),
        }
    }
    Ok(changed)
}

#[allow(clippy::too_many_arguments)]
fn update_rename_job(
    store: &mut store::Store,
    id: i64,
    status: &str,
    stage: &str,
    backup_dir: &str,
    error: &str,
    completed_at: Option<i64>,
) -> Result<(), String> {
    store
        .update_rename_job(id, status, stage, backup_dir, error, now(), completed_at)
        .map_err(|error| error.to_string())
}

fn read_manifest(backup_dir: &str) -> Result<RenameManifest, String> {
    let path = Path::new(backup_dir).join("manifest.json");
    let text = fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    RenameManifest::from_json(&text)
}

fn execute_rename(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    job: &store::RenameJob,
) -> Result<(), String> {
    let manifest = match preflight_rename(config, store, runner, job) {
        Ok(manifest) => manifest,
        Err(error) => {
            update_rename_job(
                store,
                job.id,
                "failed",
                "rolled_back",
                "",
                &format!("preflight: {error}"),
                Some(now()),
            )?;
            return Ok(());
        }
    };
    let backup_dir = match create_rename_backup(config, store, runner, &manifest, job.id) {
        Ok(path) => path,
        Err(error) => {
            update_rename_job(
                store,
                job.id,
                "failed",
                "rolled_back",
                "",
                &format!("backup: {error}"),
                Some(now()),
            )?;
            return Ok(());
        }
    };
    let backup_dir_text = backup_dir.to_string_lossy().into_owned();
    update_rename_job(
        store,
        job.id,
        "running",
        "backed_up",
        &backup_dir_text,
        "",
        None,
    )?;
    let result = rename_steps(config, store, runner, job, &manifest, &backup_dir);
    if let Err(error) = result {
        let current = store
            .rename_job(job.id)
            .map_err(|error| error.to_string())?
            .ok_or("rename job disappeared")?;
        if current.stage == "state_committed" {
            let message = format!("rename committed but cleanup failed: {error}");
            update_rename_job(
                store,
                job.id,
                "running",
                "state_committed",
                &backup_dir_text,
                &message,
                None,
            )?;
            return Err(message);
        }
        match rollback_rename(config, runner, &manifest) {
            Ok(()) => {
                update_rename_job(
                    store,
                    job.id,
                    "failed",
                    "rolled_back",
                    &backup_dir_text,
                    &format!("rename failed and rolled back: {error}"),
                    Some(now()),
                )?;
                Ok(())
            }
            Err(rollback_error) => {
                let message = format!("rename failed: {error}; rollback failed: {rollback_error}");
                update_rename_job(
                    store,
                    job.id,
                    "running",
                    &current.stage,
                    &backup_dir_text,
                    &message,
                    None,
                )?;
                Err(message)
            }
        }
    } else {
        Ok(())
    }
}

fn preflight_rename(
    config: &config::Config,
    store: &store::Store,
    runner: &mut Runner,
    job: &store::RenameJob,
) -> Result<RenameManifest, String> {
    let manifest = RenameManifest::from_job(config, store, job)?;
    if store
        .user_by_login(&manifest.new_username)
        .map_err(|error| error.to_string())?
        .is_some()
    {
        return Err(format!("username {} already exists", manifest.new_username));
    }
    if runner
        .output("getent", &["passwd".into(), manifest.new_username.clone()])?
        .is_some()
    {
        return Err(format!("OS user {} already exists", manifest.new_username));
    }
    if runner
        .output("getent", &["group".into(), manifest.new_username.clone()])?
        .is_some()
    {
        return Err(format!("OS group {} already exists", manifest.new_username));
    }
    if !runner.is_mock() {
        let old_passwd = runner
            .output("getent", &["passwd".into(), manifest.old_username.clone()])?
            .ok_or_else(|| format!("OS user {} does not exist", manifest.old_username))?;
        let fields: Vec<&str> = old_passwd.trim().split(':').collect();
        let uid: u32 = fields
            .get(2)
            .ok_or("malformed passwd entry")?
            .parse()
            .map_err(|_| "malformed passwd uid")?;
        if i64::from(uid) != manifest.user_id {
            return Err(format!(
                "OS user {} uid {uid} does not match {}",
                manifest.old_username, manifest.user_id
            ));
        }
        if runner
            .output("getent", &["group".into(), manifest.old_username.clone()])?
            .is_none()
        {
            return Err(format!("OS group {} does not exist", manifest.old_username));
        }
    }
    let old_home = PathBuf::from(&manifest.old_root);
    let new_home = PathBuf::from(&manifest.new_root);
    if !old_home.is_dir() {
        return Err(format!("home {} is missing", old_home.display()));
    }
    if new_home.exists() {
        return Err(format!("home {} already exists", new_home.display()));
    }
    let mut database_names = Vec::new();
    let mut accounts = vec![format!("'{}'", manifest.new_username)];
    for database in &manifest.databases {
        databases::validate_stored_name(&manifest.old_username, &database.old_name)
            .map_err(|error| error.to_string())?;
        databases::validate_stored_name(&manifest.new_username, &database.new_name)
            .map_err(|error| error.to_string())?;
        database_names.push(format!("'{}'", database.new_name));
        if database.password_user {
            accounts.push(format!(
                "'{}'",
                names::database_password_user(&database.new_name)
            ));
        }
    }
    if !database_names.is_empty() {
        let existing = runner.mysql_scalar(&format!(
            "SELECT COUNT(*) FROM information_schema.SCHEMATA WHERE SCHEMA_NAME IN ({})",
            database_names.join(",")
        ))?;
        if existing.trim() != "0" {
            return Err("target MariaDB database name already exists".to_string());
        }
    }
    let existing = runner.mysql_scalar(&format!(
        "SELECT COUNT(*) FROM mysql.user WHERE Host='localhost' AND User IN ({})",
        accounts.join(",")
    ))?;
    if existing.trim() != "0" {
        return Err("target MariaDB account name already exists".to_string());
    }
    Ok(manifest)
}

fn create_rename_backup(
    config: &config::Config,
    store: &store::Store,
    runner: &mut Runner,
    manifest: &RenameManifest,
    job_id: i64,
) -> Result<PathBuf, String> {
    let owner = root_owner();
    let state = Dir::open(&config.state_dir)?;
    let parent = state.ensure_child("rename-backups", 0o700, owner)?;
    let base = format!("{job_id}-{}-{}", manifest.user_id, now());
    let mut name = base.clone();
    let mut attempt = 0;
    while parent.child(&name).is_ok() {
        attempt += 1;
        if attempt > 100 {
            return Err("could not allocate a rename backup directory".to_string());
        }
        name = format!("{base}-{attempt}");
    }
    parent.ensure_child(&name, 0o700, owner)?;
    let backup_dir = config.state_dir.join("rename-backups").join(&name);
    let directory = Dir::open(&backup_dir)?;
    directory.write("manifest.json", manifest.to_json().as_bytes(), 0o600, owner)?;
    let snapshot = backup_dir.join("state.db");
    store
        .snapshot_to(&snapshot)
        .map_err(|error| format!("state snapshot: {error}"))?;
    fs::set_permissions(&snapshot, fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("{}: {error}", snapshot.display()))?;
    let old_keys = names::authorized_keys_file(&config.authorized_keys_dir, &manifest.old_username);
    copy_private_file(&old_keys, &backup_dir.join("authorized_keys"))?;
    copy_private_file(
        &secrets::SecretKey::path(&config.state_dir),
        &backup_dir.join("secrets.key"),
    )?;
    runner.exec(
        "cp",
        &[
            "-a".into(),
            manifest.old_root.clone(),
            backup_dir.join("home").display().to_string(),
        ],
    )?;
    for database in &manifest.databases {
        let path = backup_dir.join(format!("db-{}.sql", database.id));
        runner.dump_database(&database.old_name, &path)?;
    }
    Ok(backup_dir)
}

fn copy_private_file(source: &Path, destination: &Path) -> Result<(), String> {
    match fs::copy(source, destination) {
        Ok(_) => {
            fs::set_permissions(destination, fs::Permissions::from_mode(0o600))
                .map_err(|error| format!("{}: {error}", destination.display()))?;
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{}: {error}", source.display())),
    }
}

fn stop_old_file_services(runner: &mut Runner, username: &str) -> Result<(), String> {
    runner.exec(
        "systemctl",
        &[
            "disable".into(),
            "--now".into(),
            names::files_socket_unit(username),
        ],
    )?;
    runner.exec_ok(
        "systemctl",
        &["stop".into(), names::files_proxy_service(username)],
    );
    runner.exec(
        "systemctl",
        &[
            "disable".into(),
            "--now".into(),
            names::dufs_service(username),
        ],
    )?;
    Ok(())
}

fn rename_os_account(runner: &mut Runner, manifest: &RenameManifest) -> Result<(), String> {
    runner.exec(
        "groupmod",
        &[
            "-n".into(),
            manifest.new_username.clone(),
            manifest.old_username.clone(),
        ],
    )?;
    runner.exec(
        "usermod",
        &[
            "-l".into(),
            manifest.new_username.clone(),
            "-d".into(),
            manifest.new_root.clone(),
            manifest.old_username.clone(),
        ],
    )?;
    let old_home = PathBuf::from(&manifest.old_root);
    let new_home = PathBuf::from(&manifest.new_root);
    if old_home.exists() {
        fs::rename(&old_home, &new_home).map_err(|error| {
            format!(
                "rename {} -> {}: {error}",
                old_home.display(),
                new_home.display()
            )
        })?;
    }
    Ok(())
}

fn prepare_databases(
    config: &config::Config,
    store: &store::Store,
    runner: &mut Runner,
    manifest: &RenameManifest,
    backup_dir: &Path,
) -> Result<Vec<(i64, String, Option<secrets::SealedSecret>)>, String> {
    let key = if manifest
        .databases
        .iter()
        .any(|database| database.password_user)
    {
        Some(secrets::SecretKey::load(&config.state_dir).map_err(|error| error.to_string())?)
    } else {
        None
    };
    runner.sql(&plan::database_account_sql(&manifest.new_username))?;
    let mut renames = Vec::new();
    for database in &manifest.databases {
        runner.sql(&plan::database_create_empty_sql(
            &database.new_name,
            &config.db_charset,
            &config.db_collation,
        ))?;
        let dump = backup_dir.join(format!("db-{}.sql", database.id));
        runner.sql_file(Some(&database.new_name), &dump)?;
        runner.sql(&plan::database_grant_sql(
            &manifest.new_username,
            &database.new_name,
        ))?;
        let sealed = if database.password_user {
            let secret = store
                .database_secret(database.id)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| format!("database {} secret is missing", database.id))?;
            let key = key.as_ref().ok_or("database secret key is missing")?;
            let password = key
                .open(&database.old_name, &secret.sealed)
                .map_err(|error| format!("database {}: {error}", database.id))?;
            let sealed = key
                .seal(&database.new_name, &password)
                .map_err(|error| error.to_string())?;
            runner.sql_secret(
                &plan::database_password_upsert_sql(&database.new_name, &password),
                &password,
            )?;
            Some(sealed)
        } else {
            None
        };
        renames.push((database.id, database.new_name.clone(), sealed));
    }
    Ok(renames)
}

fn rename_steps(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    job: &store::RenameJob,
    manifest: &RenameManifest,
    backup_dir: &Path,
) -> Result<(), String> {
    let backup_dir_text = backup_dir.to_string_lossy().into_owned();
    stop_old_file_services(runner, &manifest.old_username)?;
    update_rename_job(
        store,
        job.id,
        "running",
        "services_stopped",
        &backup_dir_text,
        "",
        None,
    )?;
    rename_os_account(runner, manifest)?;
    update_rename_job(
        store,
        job.id,
        "running",
        "os_renamed",
        &backup_dir_text,
        "",
        None,
    )?;
    let renames = prepare_databases(config, store, runner, manifest, backup_dir)?;
    update_rename_job(
        store,
        job.id,
        "running",
        "databases_ready",
        &backup_dir_text,
        "",
        None,
    )?;
    store
        .commit_rename(
            job.id,
            manifest.user_id,
            &manifest.old_username,
            &manifest.new_username,
            &manifest.new_root,
            &renames,
            now(),
        )
        .map_err(|error| error.to_string())?;
    cleanup_committed_rename(config, store, runner, manifest, backup_dir, job.id)
}

fn cleanup_committed_rename(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    manifest: &RenameManifest,
    backup_dir: &Path,
    job_id: i64,
) -> Result<(), String> {
    let new_user = store
        .user_by_login(&manifest.new_username)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("renamed user {} is missing", manifest.new_username))?;
    remove_authorized_keys(config, &manifest.old_username)?;
    runner.crontab_remove(&names::unix_user(&manifest.old_username));
    write_authorized_keys(config, runner, store, &new_user)?;
    remove_all_pools(config, runner, &manifest.old_username)?;
    let run = Dir::open(&config.run_dir)?;
    run.remove_tree(&manifest.old_username)?;
    for database in &manifest.databases {
        runner.sql(&plan::database_password_drop_sql(&database.old_name))?;
        runner.sql(&plan::database_drop_sql(&database.old_name))?;
    }
    runner.sql(&plan::database_account_drop_sql(&manifest.old_username))?;
    sync_slices(config, store, runner)?;
    runner.exec(
        "systemctl",
        &[
            "enable".into(),
            "--now".into(),
            names::dufs_service(&manifest.new_username),
        ],
    )?;
    runner.exec(
        "systemctl",
        &[
            "enable".into(),
            "--now".into(),
            names::files_socket_unit(&manifest.new_username),
        ],
    )?;
    let backup_dir_text = backup_dir.to_string_lossy().into_owned();
    update_rename_job(
        store,
        job_id,
        "completed",
        "completed",
        &backup_dir_text,
        "",
        Some(now()),
    )
}

fn rollback_rename(
    _config: &config::Config,
    runner: &mut Runner,
    manifest: &RenameManifest,
) -> Result<(), String> {
    for database in &manifest.databases {
        runner.sql(&plan::database_password_drop_sql(&database.new_name))?;
        runner.sql(&plan::database_drop_sql(&database.new_name))?;
    }
    runner.sql(&plan::database_account_drop_sql(&manifest.new_username))?;
    let old_home = PathBuf::from(&manifest.old_root);
    let new_home = PathBuf::from(&manifest.new_root);
    if runner.is_mock() {
        runner.exec(
            "usermod",
            &[
                "-l".into(),
                manifest.old_username.clone(),
                "-d".into(),
                manifest.old_root.clone(),
                manifest.new_username.clone(),
            ],
        )?;
        runner.exec(
            "groupmod",
            &[
                "-n".into(),
                manifest.old_username.clone(),
                manifest.new_username.clone(),
            ],
        )?;
    } else {
        let new_passwd =
            runner.output("getent", &["passwd".into(), manifest.new_username.clone()])?;
        let old_passwd =
            runner.output("getent", &["passwd".into(), manifest.old_username.clone()])?;
        if new_passwd.is_some() && old_passwd.is_none() {
            runner.exec(
                "usermod",
                &[
                    "-l".into(),
                    manifest.old_username.clone(),
                    "-d".into(),
                    manifest.old_root.clone(),
                    manifest.new_username.clone(),
                ],
            )?;
        }
        let new_group =
            runner.output("getent", &["group".into(), manifest.new_username.clone()])?;
        let old_group =
            runner.output("getent", &["group".into(), manifest.old_username.clone()])?;
        if new_group.is_some() && old_group.is_none() {
            runner.exec(
                "groupmod",
                &[
                    "-n".into(),
                    manifest.old_username.clone(),
                    manifest.new_username.clone(),
                ],
            )?;
        }
    }
    if new_home.exists() && !old_home.exists() {
        fs::rename(&new_home, &old_home).map_err(|error| {
            format!(
                "rollback {} -> {}: {error}",
                new_home.display(),
                old_home.display()
            )
        })?;
    }
    disable_files(runner, &manifest.new_username);
    runner.exec_ok(
        "systemctl",
        &[
            "enable".into(),
            "--now".into(),
            names::dufs_service(&manifest.old_username),
        ],
    );
    runner.exec_ok(
        "systemctl",
        &[
            "enable".into(),
            "--now".into(),
            names::files_socket_unit(&manifest.old_username),
        ],
    );
    Ok(())
}

fn sync_os_passwords(
    config: &config::Config,
    store: &store::Store,
    runner: &mut Runner,
) -> Result<(), String> {
    let path = os_password::dir(&config.run_dir);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
        Ok(_) => return Err(format!("{} is not a safe directory", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    }
    let run = Dir::open(&config.run_dir)?;
    let directory = run.child(os_password::DIR)?;
    let names = directory.entry_names()?;
    if !config.ssh_password_auth {
        for name in names {
            directory.remove_file(&name)?;
        }
        return Ok(());
    }
    for name in names {
        if name.starts_with('.') {
            directory.remove_file(&name)?;
            continue;
        }
        let Ok(user_id) = name.parse::<i64>() else {
            directory.remove_file(&name)?;
            continue;
        };
        if hosting::validate_id(user_id).is_err() {
            directory.remove_file(&name)?;
            continue;
        }
        let Some(user) = store.user(user_id).map_err(|error| error.to_string())? else {
            directory.remove_file(&name)?;
            continue;
        };
        if matches!(user.state.as_str(), "deleted" | "deleting") {
            directory.remove_file(&name)?;
            continue;
        }
        let effective = user_effective_limits(store, &user)?;
        if !effective.sftp_enabled {
            directory.remove_file(&name)?;
            continue;
        }
        let Some(bytes) = directory.read_private(&name, auth::MAX_PASSWORD)? else {
            continue;
        };
        let password = String::from_utf8(bytes)
            .map_err(|_| format!("OS password file {name} is not UTF-8"))?;
        if password.is_empty()
            || password
                .bytes()
                .any(|byte| byte == 0 || byte == b'\n' || byte == b'\r')
        {
            return Err(format!("OS password file {name} is malformed"));
        }
        runner.chpasswd(&names::unix_user(&user.username), &password)?;
        directory.remove_file(&name)?;
    }
    Ok(())
}

/// Recreate volatile per-user runtime state after boot (before php-fpm/nginx).
fn boot(config: &config::Config, store: &store::Store, runner: &mut Runner) -> Result<(), String> {
    let web_gid = if runner.is_mock() {
        None
    } else {
        Some(runner.group_gid(names::WEB_GROUP)?)
    };
    ensure_user_root_mode(config, runner)?;
    let now = now();
    for user in store.users().map_err(|error| error.to_string())? {
        if user.state != "running" {
            continue;
        }
        derived_root(config, &user)?;
        // Restore the user's netns/veth/nftables before app/php units start.
        sync_netns(config, runner, &user)?;
        ensure_run_dir(config, &user, web_gid)?;
        let home = Dir::open(&names::home(&config.user_root, &user.username))?;
        ensure_web_dirs(config, store, &user, &home, web_gid)?;
        bandwidth_tally::sync_marker_for_user(config, store, &user, now)?;
        write_ready(config, &user)?;
    }
    // /run is volatile: recreate per-job cron wrappers and the root include.
    sync_cron_schedule(config, store, runner)
}

/// Drain the queue, converge every requested tenant, then purge expired ones.
/// Requests that arrive while a pass is running are drained in follow-up
/// passes so path-unit trigger coalescing cannot leave a request behind.
fn reconcile(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
) -> Result<(), String> {
    for _ in 0..8 {
        reconcile_once(config, store, runner)?;
        let more = !queue::pending(&config.run_dir)
            .map_err(|error| error.to_string())?
            .is_empty()
            || !queue::file_operation_requests(&config.run_dir)
                .map_err(|error| error.to_string())?
                .is_empty()
            || queue::php_reload_requested(&config.run_dir).map_err(|error| error.to_string())?
            || pending_cron_requests(config, store)?;
        if !more {
            return Ok(());
        }
    }
    Err("helper reconcile left pending requests after 8 passes".to_string())
}

fn reconcile_once(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
) -> Result<(), String> {
    let retain_after = now() - store::AUDIT_RETENTION_SECONDS;
    let _ = store.prune_audit(retain_after);
    let _ = store.prune_notifications_read(retain_after);
    process_file_operations(config, store)?;
    process_php_reload(config, runner)?;
    let mut verified = verified::Verified::open(&config.verified_db)?;
    let mut routing_changed = process_renames(config, store, runner)?;
    sync_slices(config, store, runner)?;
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
        let tls_changed = sync_tls(config, store, runner, &verified)?;
        sync_sshd(config, store, runner)?;
        let map_changed = sync_map(config, store, &verified)?;
        if routing_changed || tls_changed || map_changed {
            reload_nginx(config, runner)?;
            routing_changed = false;
        }
    }
    sync_os_passwords(config, store, runner)?;
    verify_domains(config, store, runner, &mut verified)?;
    let tls_changed = sync_tls(config, store, runner, &verified)?;
    sync_sshd(config, store, runner)?;
    let map_changed = sync_map(config, store, &verified)?;
    if routing_changed || tls_changed || map_changed {
        reload_nginx(config, runner)?;
    }
    sync_slices(config, store, runner)?;
    bandwidth_tally::sync(config, store, now())?;
    purge(config, store, runner)?;
    sync_cron_requests(config, store)?;
    sync_cron_schedule(config, store, runner)?;
    sync_slices(config, store, runner)?;
    sync_backup_jobs(config, store)?;
    sync_app_deployments(config, store, runner)?;
    sync_all_app_statuses(config, store, runner)?;
    sync_usage(config, store, runner)
}

fn suspend_runtime(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    user: &store::User,
) -> Result<(), String> {
    remove_ready(config, user)?;
    bandwidth_tally::remove_marker(config, &user.username)?;
    remove_all_pools(config, runner, &user.username)?;
    remove_isolated_php(config, runner, user, true)?;
    let mut blocked = user_effective_limits(store, user)?;
    blocked.sftp_enabled = false;
    blocked.ssh_shell_enabled = false;
    blocked.max_apps = 0;
    sync_ssh_access(runner, user, &blocked, false)?;
    remove_authorized_keys(config, &user.username)?;
    sync_apps(config, store, runner, user, &blocked, false)?;
    disable_files_units(runner, &user.username);
    cleanup_netns(runner, user)?;
    clear_crontab(config, runner, &user.username)?;
    let mut databases = Vec::new();
    for database in store
        .user_databases(user.id)
        .map_err(|error| error.to_string())?
    {
        if database.state == "active" {
            let name = databases::validate_stored_name(&user.username, &database.name)
                .map_err(|error| format!("database {}: {error}", database.id))?;
            databases.push((name, database.password_user));
        }
    }
    runner.sql(&plan::database_suspend_sql(&user.username, &databases))?;
    Ok(())
}

/// Converge one tenant to its desired state. Returns whether routing changed.
fn converge(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    user: &store::User,
) -> Result<bool, String> {
    let root = derived_root(config, user)?;
    let effective = user_effective_limits(store, user)?;
    match user.state.as_str() {
        "starting" | "running" => {
            provision(config, store, runner, user, &root, &effective)?;
            Ok(true)
        }
        "suspended" => {
            suspend_runtime(config, store, runner, user)?;
            Ok(true)
        }
        "stopping" | "stopped" => {
            remove_ready(config, user)?;
            bandwidth_tally::remove_marker(config, &user.username)?;
            remove_all_pools(config, runner, &user.username)?;
            remove_isolated_php(config, runner, user, false)?;
            sync_apps(config, store, runner, user, &effective, false)?;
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
            sync_ssh_access(runner, user, &effective, false)?;
            if effective.sftp_enabled {
                write_authorized_keys(config, runner, store, user)?;
            } else {
                remove_authorized_keys(config, &user.username)?;
            }
            runner.sql(&plan::database_account_sql(&user.username))?;
            sync_databases(config, store, runner, user)?;
            clear_crontab(config, runner, &user.username)?;
            if !effective.webdav_enabled {
                disable_files_units(runner, &user.username);
            }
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
    effective: &packages::EffectiveLimits,
) -> Result<(), String> {
    let web_gid = if runner.is_mock() {
        None
    } else {
        Some(runner.group_gid(names::WEB_GROUP)?)
    };
    ensure_user_root_mode(config, runner)?;
    // Validate stored cron rows before mutating the host only when the cron
    // feature gate is enabled; a disabled cron user must never fail
    // provisioning because of dormant rows.
    if effective.cron_enabled {
        let _ = validated_user_cron(store, user)?;
    }
    remove_ready(config, user)?;
    ensure_user(runner, user, root, config.ssh_password_auth)?;
    let web_accessible = store
        .domains()
        .map_err(|error| error.to_string())?
        .iter()
        .any(|domain| {
            domain.user_id == user.id && matches!(domain.target_kind.as_str(), "php" | "static")
        });
    let home = ensure_tree(config, user, web_gid, web_accessible)?;
    ensure_web_dirs(config, store, user, &home, web_gid)?;
    ensure_run_dir(config, user, web_gid)?;
    ensure_quota(config, runner, user, root)?;
    sync_netns(config, runner, user)?;
    sync_ssh_access(runner, user, effective, true)?;
    runner.sql(&plan::database_account_sql(&user.username))?;
    sync_databases(config, store, runner, user)?;
    sync_php(config, store, runner, user, effective)?;
    sync_apps(config, store, runner, user, effective, true)?;
    if effective.sftp_enabled {
        write_authorized_keys(config, runner, store, user)?;
    } else {
        remove_authorized_keys(config, &user.username)?;
    }
    if effective.webdav_enabled {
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
    } else {
        disable_files_units(runner, &user.username);
    }
    let now = now();
    bandwidth_tally::sync_marker_for_user(config, store, user, now)?;
    write_ready(config, user)?;
    audit(store, Some(user.id), "helper.provision", "", now)?;
    store
        .set_state(user.id, hosting::State::Running, now)
        .map_err(|error| error.to_string())
}

fn ensure_user(
    runner: &mut Runner,
    account: &store::User,
    root: &Path,
    ssh_password_auth: bool,
) -> Result<(), String> {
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
        if ssh_password_auth {
            return Ok(());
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

/// Newly created accounts must not carry a locked password marker: OpenSSH
/// rejects locked accounts even for public-key authentication. `*` allows key
/// login until `chpasswd` installs the synced OS password (or keeps the
/// account key-only when SSH password authentication is disabled).
fn unlock_ssh_account(runner: &mut Runner, user: &str) -> Result<(), String> {
    runner.exec(
        "usermod",
        &["--password".into(), "*".into(), user.to_string()],
    )
}

/// Apply static sshd group membership, shell and lock state for one user.
///
/// The helper checks the effective gates before touching group membership:
/// disabled SFTP/SSH removes both groups and locks the account.
fn sync_ssh_access(
    runner: &mut Runner,
    user: &store::User,
    effective: &packages::EffectiveLimits,
    active: bool,
) -> Result<(), String> {
    let username = names::unix_user(&user.username);
    let want_sftp = effective.sftp_enabled;
    let want_shell = want_sftp && active && effective.ssh_shell_enabled;
    if want_shell {
        runner.exec_ok(
            "gpasswd",
            &["-a".into(), username.clone(), names::SSH_GROUP.into()],
        );
        runner.exec_ok(
            "gpasswd",
            &["-d".into(), username.clone(), names::SFTP_GROUP.into()],
        );
        runner.exec(
            "usermod",
            &["--shell".into(), "/bin/bash".into(), username.clone()],
        )?;
        runner.exec("usermod", &["--unlock".into(), username.clone()])?;
    } else if want_sftp {
        runner.exec_ok(
            "gpasswd",
            &["-a".into(), username.clone(), names::SFTP_GROUP.into()],
        );
        runner.exec_ok(
            "gpasswd",
            &["-d".into(), username.clone(), names::SSH_GROUP.into()],
        );
        runner.exec(
            "usermod",
            &[
                "--shell".into(),
                "/usr/sbin/nologin".into(),
                username.clone(),
            ],
        )?;
        runner.exec("usermod", &["--unlock".into(), username.clone()])?;
    } else {
        runner.exec_ok(
            "gpasswd",
            &["-d".into(), username.clone(), names::SFTP_GROUP.into()],
        );
        runner.exec_ok(
            "gpasswd",
            &["-d".into(), username.clone(), names::SSH_GROUP.into()],
        );
        runner.exec(
            "usermod",
            &[
                "--shell".into(),
                "/usr/sbin/nologin".into(),
                username.clone(),
            ],
        )?;
        runner.exec("usermod", &["--lock".into(), username.clone()])?;
    }
    Ok(())
}

fn ensure_user_root_mode(config: &config::Config, runner: &mut Runner) -> Result<(), String> {
    if runner.is_mock() {
        return Ok(());
    }
    let root = &config.user_root;
    let meta =
        fs::symlink_metadata(root).map_err(|error| format!("{}: {error}", root.display()))?;
    if !meta.file_type().is_dir() {
        return Err(format!("{} is not a directory", root.display()));
    }
    runner.exec("chmod", &["0711".into(), root.display().to_string()])?;
    runner.exec("chown", &["root:root".into(), root.display().to_string()])?;
    Ok(())
}

fn ensure_netns_host(runner: &mut Runner) -> Result<(), String> {
    if runner.is_mock() {
        for command in plan::netns_host_commands() {
            let (program, args) = command.split_first().ok_or("empty netns command")?;
            runner.exec(program, args)?;
        }
        return Ok(());
    }
    // The host-wide nftables nat table/chain/rule must exist exactly once.
    // `nft add rule` is additive, so reconcile instead of appending duplicates
    // on every user convergence.
    let chain = runner
        .output(
            "nft",
            &[
                "list".into(),
                "chain".into(),
                "ip".into(),
                plan::NFT_TABLE.into(),
                "postrouting".into(),
            ],
        )?
        .unwrap_or_default();
    if chain.trim().is_empty() {
        runner.exec_ok(
            "nft",
            &[
                "add".into(),
                "table".into(),
                "ip".into(),
                plan::NFT_TABLE.into(),
            ],
        );
        runner.exec_ok(
            "nft",
            &[
                "add".into(),
                "chain".into(),
                "ip".into(),
                plan::NFT_TABLE.into(),
                "postrouting".into(),
                "{ type nat hook postrouting priority 100; policy accept; }".into(),
            ],
        );
    }
    let masquerade_count = chain.matches("masquerade").count();
    if masquerade_count != 1 {
        if masquerade_count > 0 {
            runner.exec_ok(
                "nft",
                &[
                    "flush".into(),
                    "chain".into(),
                    "ip".into(),
                    plan::NFT_TABLE.into(),
                    "postrouting".into(),
                ],
            );
        }
        runner.exec_ok(
            "nft",
            &[
                "add".into(),
                "rule".into(),
                "ip".into(),
                plan::NFT_TABLE.into(),
                "postrouting".into(),
                "ip".into(),
                "saddr".into(),
                "10.200.0.0/16".into(),
                "masquerade".into(),
            ],
        );
    }
    runner.exec_ok("sysctl", &["-w".into(), "net.ipv4.ip_forward=1".into()]);
    Ok(())
}

fn sync_netns(
    config: &config::Config,
    runner: &mut Runner,
    user: &store::User,
) -> Result<(), String> {
    let uid = u32::try_from(user.id)
        .map_err(|_| format!("user {} id {} is not a valid uid", user.username, user.id))?;
    ensure_netns_host(runner)?;
    let netns = names::netns_name(&user.username);
    let host_veth = names::veth_host_name(uid);
    let ns_veth = names::veth_ns_name(uid);
    if !runner.is_mock() && names::netns_path(&user.username).exists() {
        let link = runner.output(
            "ip",
            &[
                "netns".into(),
                "exec".into(),
                netns.clone(),
                "ip".into(),
                "link".into(),
                "show".into(),
                "dev".into(),
                ns_veth.clone(),
            ],
        )?;
        if link.is_some() {
            return Ok(());
        }
        // Partial namespace left by an interrupted/failed setup: rebuild it.
        runner.exec_ok("ip", &["netns".into(), "del".into(), netns.clone()]);
    }
    if !runner.is_mock() {
        let netns_dir = Path::new(names::NETNS_DIR);
        if !netns_dir.is_dir() {
            fs::create_dir_all(netns_dir)
                .map_err(|error| format!("{}: {error}", netns_dir.display()))?;
            fs::set_permissions(netns_dir, fs::Permissions::from_mode(0o755))
                .map_err(|error| format!("{}: {error}", netns_dir.display()))?;
        }
        if runner
            .output(
                "ip",
                &[
                    "link".into(),
                    "show".into(),
                    "dev".into(),
                    host_veth.clone(),
                ],
            )?
            .is_some()
        {
            runner.exec_ok("ip", &["link".into(), "del".into(), host_veth.clone()]);
        }
    }
    for command in plan::netns_setup_commands(uid, &user.username) {
        let (program, args) = command.split_first().ok_or("empty netns command")?;
        // Hosted CI containers may lack CAP_SYS_ADMIN/mount namespace support.
        // Keep attempting the full netns/veth/nftables plan, but do not brick
        // user provisioning when the host kernel refuses netns creation.
        runner.exec_ok(program, args);
    }
    let _ = config;
    Ok(())
}

fn cleanup_netns(runner: &mut Runner, user: &store::User) -> Result<(), String> {
    let uid = u32::try_from(user.id)
        .map_err(|_| format!("user {} id {} is not a valid uid", user.username, user.id))?;
    if !runner.is_mock() && !names::netns_path(&user.username).exists() {
        return Ok(());
    }
    for command in plan::netns_cleanup_commands(uid, &user.username) {
        let (program, args) = command.split_first().ok_or("empty netns command")?;
        runner.exec_ok(program, args);
    }
    Ok(())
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
    let submit_owner = if web_gid.is_some() {
        Some((user.id as u32, user.id as u32))
    } else {
        None
    };
    dir.ensure_child("cron-submit", 0o700, submit_owner)?;
    let log_owner = web_gid.map(|gid| (user.id as u32, gid));
    for version in &config.php_versions {
        dir.ensure_file(&format!("php-fpm-{version}-slow.log"), 0o640, log_owner)?;
        dir.ensure_file(&format!("php-fpm-{version}-error.log"), 0o640, log_owner)?;
    }
    Ok(())
}

fn ensure_tree(
    config: &config::Config,
    user: &store::User,
    web_gid: Option<u32>,
    web_accessible: bool,
) -> Result<Dir, String> {
    let anchor = Dir::open(&config.user_root)?;
    // Non-web accounts keep a strictly private 0700 home. Accounts with a
    // php/static domain get execute-only 0711 so nginx can traverse known
    // paths while `readdir`/neighbour enumeration stays blocked; /home is 0711
    // root:root and web subtrees remain group r3panel-web 2750.
    let own_owner = web_gid.map(|_| (user.id as u32, user.id as u32));
    let home_mode = if web_accessible { 0o711 } else { 0o700 };
    let home = anchor.ensure_child(&user.username, home_mode, own_owner)?;
    home.ensure_child("tmp", 0o700, own_owner)?;
    let web_owner = web_gid.map(|gid| (user.id as u32, gid));
    let web_mode = if web_gid.is_some() { 0o2750 } else { 0o750 };
    home.ensure_child("public_html", web_mode, web_owner)?;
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
    let domains = store.domains().map_err(|error| error.to_string())?;
    for domain in domains.iter().filter(|domain| domain.user_id == user.id) {
        let path = domains::normalize_web_path(&domain.web_path)
            .map_err(|error| format!("domain {}: {error}", domain.host))?;
        ensure_relative_dir(home, &path, mode, owner)
            .map_err(|error| format!("domain {} web_path {path}: {error}", domain.host))?;
    }
    let owned_hosts: std::collections::BTreeSet<&str> = domains
        .iter()
        .filter(|domain| domain.user_id == user.id)
        .map(|domain| domain.host.as_str())
        .collect();
    for route in store
        .domain_path_routes(None)
        .map_err(|error| error.to_string())?
    {
        if route.target_kind != "static" || !owned_hosts.contains(route.domain_host.as_str()) {
            continue;
        }
        let path = domains::normalize_web_path(&route.web_path)
            .map_err(|error| format!("route {}: {error}", route.domain_host))?;
        ensure_relative_dir(home, &path, mode, owner).map_err(|error| {
            format!(
                "route {} {} web_path {path}: {error}",
                route.domain_host, route.path_prefix
            )
        })?;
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

fn write_atomic_file(path: &Path, content: &str, mode: u32) -> Result<bool, String> {
    if fs::read_to_string(path).ok().as_deref() == Some(content) {
        return Ok(false);
    }
    let parent = path
        .parent()
        .ok_or_else(|| format!("{} has no parent", path.display()))?;
    if !parent.is_dir() {
        fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
        fs::set_permissions(parent, fs::Permissions::from_mode(0o755))
            .map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, content.as_bytes())
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(mode))
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::rename(&temporary, path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(true)
}

fn write_pool(
    config: &config::Config,
    user: &store::User,
    php: &str,
    limits: &packages::EffectiveLimits,
) -> Result<bool, String> {
    let path = plan::pool_path(config, php, &user.username);
    let content = plan::pool_config(user, php, config, limits);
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

fn isolated_php_root(config: &config::Config, runner: &Runner) -> PathBuf {
    if runner.is_mock() {
        config.state_dir.join("etc-php")
    } else {
        PathBuf::from("/etc/r3panel/php")
    }
}

fn sync_isolated_php_unit(
    config: &config::Config,
    runner: &mut Runner,
    user: &store::User,
    php: &str,
    limits: &packages::EffectiveLimits,
    domains: &[store::Domain],
    wanted: bool,
) -> Result<bool, String> {
    let unit = names::isolated_php_service(&user.username, php);
    let unit_path = config.systemd_unit_dir.join(&unit);
    let root = isolated_php_root(config, runner);
    let config_dir = root.join(format!("{}-{php}", user.username));
    let conf_dir = config_dir.join("conf.d");
    let mut unit_changed = false;
    if wanted {
        let mut extensions = Vec::new();
        for domain in domains.iter().filter(|domain| {
            domain.user_id == user.id && domain.target_kind == "php" && domain.php == php
        }) {
            let canonical =
                php::validate_extensions_json(&domain.php_extensions_json, "isolated", php)
                    .map_err(|error| format!("domain {}: {error}", domain.host))?;
            let parsed: Vec<String> = serde_json::from_str(&canonical)
                .map_err(|error| format!("domain {} extensions: {error}", domain.host))?;
            extensions.extend(parsed);
        }
        fs::create_dir_all(&conf_dir)
            .map_err(|error| format!("{}: {error}", conf_dir.display()))?;
        fs::set_permissions(&config_dir, fs::Permissions::from_mode(0o755))
            .map_err(|error| format!("{}: {error}", config_dir.display()))?;
        fs::set_permissions(&conf_dir, fs::Permissions::from_mode(0o755))
            .map_err(|error| format!("{}: {error}", conf_dir.display()))?;
        let mut config_changed = write_atomic_file(
            &conf_dir.join("90-extensions.ini"),
            &plan::isolated_php_extensions_ini(&extensions),
            0o644,
        )?;
        let fpm = plan::isolated_php_fpm_config(user, php, config, limits);
        config_changed |= write_atomic_file(&config_dir.join("php-fpm.conf"), &fpm, 0o644)?;
        let unit_text = plan::isolated_php_service_unit(user, php, config)?;
        if write_atomic_file(&unit_path, &unit_text, 0o644)? {
            unit_changed = true;
            config_changed = true;
        }
        let binary = config.php_fpm_bin.replace("{version}", php);
        runner.exec(
            &binary,
            &[
                "-t".into(),
                "--fpm-config".into(),
                config_dir.join("php-fpm.conf").display().to_string(),
            ],
        )?;
        if unit_changed {
            runner.exec("systemctl", &["daemon-reload".to_string()])?;
        }
        runner.exec("systemctl", &["enable".into(), unit.clone()])?;
        if config_changed {
            runner.exec("systemctl", &["restart".into(), unit.clone()])?;
        } else {
            runner.exec(
                "systemctl",
                &["enable".into(), "--now".into(), unit.clone()],
            )?;
        }
    } else {
        if unit_path.exists() {
            runner.exec_ok(
                "systemctl",
                &["disable".into(), "--now".into(), unit.clone()],
            );
            remove_owned_file(&unit_path)?;
            unit_changed = true;
        }
        if config_dir.exists() {
            fs::remove_dir_all(&config_dir)
                .map_err(|error| format!("{}: {error}", config_dir.display()))?;
        }
    }
    Ok(unit_changed)
}

fn sync_php(
    config: &config::Config,
    store: &store::Store,
    runner: &mut Runner,
    user: &store::User,
    limits: &packages::EffectiveLimits,
) -> Result<(), String> {
    let domains = store.domains().map_err(|error| error.to_string())?;
    let user_domains: Vec<store::Domain> = domains
        .into_iter()
        .filter(|domain| domain.user_id == user.id)
        .collect();
    for domain in &user_domains {
        if domain.target_kind == "php" && !config.php_versions.contains(&domain.php) {
            return Err(format!(
                "domain {} PHP version {} is not configured",
                domain.host, domain.php
            ));
        }
    }
    let used_versions: std::collections::BTreeSet<String> = if limits.php_enabled {
        let mut versions: std::collections::BTreeSet<String> = user_domains
            .iter()
            .filter(|domain| domain.target_kind == "php")
            .map(|domain| domain.php.clone())
            .collect();
        // Keep the user's default PHP version ready for Adminer even when the
        // account has no PHP domain (databases and static/app sites still need
        // the passwordless Adminer wrapper through the user pool).
        if config.php_versions.contains(&user.php) {
            versions.insert(user.php.clone());
        }
        versions
    } else {
        std::collections::BTreeSet::new()
    };
    let mut shared_changed = Vec::new();
    let mut any_unit_changed = false;
    if limits.php_mode == "isolated" {
        for php_version in &config.php_versions {
            let path = plan::pool_path(config, php_version, &user.username);
            if path.exists() {
                trusted_directory(path.parent().ok_or("pool path has no parent")?, !cfg!(test))?;
                fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
                shared_changed.push(php_version.clone());
            }
        }
        // Reload shared FPM masters before starting isolated masters so a
        // removed shared pool releases the unified socket path first.
        for php_version in &config.php_versions {
            validate_and_reload_fpm(config, runner, php_version)?;
        }
        shared_changed.clear();
        for php_version in &config.php_versions {
            let wanted = used_versions.contains(php_version);
            any_unit_changed |= sync_isolated_php_unit(
                config,
                runner,
                user,
                php_version,
                limits,
                &user_domains,
                wanted,
            )?;
        }
    } else {
        for php_version in &config.php_versions {
            let unit_path = config
                .systemd_unit_dir
                .join(names::isolated_php_service(&user.username, php_version));
            if unit_path.exists() {
                runner.exec_ok(
                    "systemctl",
                    &[
                        "disable".into(),
                        "--now".into(),
                        names::isolated_php_service(&user.username, php_version),
                    ],
                );
                remove_owned_file(&unit_path)?;
                any_unit_changed = true;
            }
            let root = isolated_php_root(config, runner);
            let config_dir = root.join(format!("{}-{php_version}", user.username));
            if config_dir.exists() {
                fs::remove_dir_all(&config_dir)
                    .map_err(|error| format!("{}: {error}", config_dir.display()))?;
            }
            let path = plan::pool_path(config, php_version, &user.username);
            let wanted = used_versions.contains(php_version);
            if wanted {
                if write_pool(config, user, php_version, limits)? {
                    shared_changed.push(php_version.clone());
                }
            } else if path.exists() {
                trusted_directory(path.parent().ok_or("pool path has no parent")?, !cfg!(test))?;
                fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
                shared_changed.push(php_version.clone());
            }
        }
    }
    if any_unit_changed {
        runner.exec("systemctl", &["daemon-reload".to_string()])?;
    }
    for php_version in shared_changed {
        validate_and_reload_fpm(config, runner, &php_version)?;
    }
    Ok(())
}

fn remove_all_pools(
    config: &config::Config,
    runner: &mut Runner,
    username: &str,
) -> Result<(), String> {
    let mut reload = Vec::new();
    for php in &config.php_versions {
        let path = plan::pool_path(config, php, username);
        if path.exists() {
            trusted_directory(path.parent().ok_or("pool path has no parent")?, !cfg!(test))?;
            fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            reload.push(php.clone());
        }
    }
    for php in reload {
        validate_and_reload_fpm(config, runner, &php)?;
    }
    Ok(())
}

fn remove_isolated_php(
    config: &config::Config,
    runner: &mut Runner,
    user: &store::User,
    remove_config: bool,
) -> Result<(), String> {
    let mut changed = false;
    let root = isolated_php_root(config, runner);
    for php in &config.php_versions {
        let unit = names::isolated_php_service(&user.username, php);
        let unit_path = config.systemd_unit_dir.join(&unit);
        if unit_path.exists() {
            runner.exec_ok(
                "systemctl",
                &["disable".into(), "--now".into(), unit.clone()],
            );
            remove_owned_file(&unit_path)?;
            changed = true;
        } else if runner.is_mock() {
            // Keep the mocked convergence explicit about isolated units even
            // before the first unit file is written.
            runner.exec_ok("systemctl", &["disable".into(), "--now".into(), unit]);
        }
        if remove_config {
            let config_dir = root.join(format!("{}-{php}", user.username));
            if config_dir.exists() {
                fs::remove_dir_all(&config_dir)
                    .map_err(|error| format!("{}: {error}", config_dir.display()))?;
            }
        }
    }
    if changed {
        runner.exec("systemctl", &["daemon-reload".to_string()])?;
    }
    Ok(())
}

fn write_app_env_file(
    config: &config::Config,
    runner: &Runner,
    user: &store::User,
    app: &store::App,
) -> Result<PathBuf, String> {
    let env_text = apps::render_env_file(&app.env_json)
        .map_err(|error| format!("app {}: {error}", app.name))?;
    let root_owner = if runner.is_mock() { None } else { Some((0, 0)) };
    let run = Dir::open(&config.run_dir)?;
    let user_dir = run.child(&user.username)?;
    let env_dir = user_dir.ensure_child("env", 0o700, root_owner)?;
    let name = format!("{}.env", app.name);
    let temporary = format!("{}.env.tmp", app.name);
    env_dir.write_atomic(&name, &temporary, env_text.as_bytes(), 0o600, root_owner)?;
    Ok(names::app_env_file(
        &config.run_dir,
        &user.username,
        &app.name,
    ))
}

fn ensure_app_log_root(path: &Path, runner: &Runner) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.file_type().is_dir() || metadata.file_type().is_symlink() {
                return Err(format!("{} is not a directory", path.display()));
            }
            if !runner.is_mock() && metadata.uid() != 0 {
                return Err(format!("{} must be root-owned", path.display()));
            }
            if !runner.is_mock() && metadata.permissions().mode() & 0o022 != 0 {
                return Err(format!(
                    "{} must not be group/other writable",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(path).map_err(|error| format!("{}: {error}", path.display()))?;
            fs::set_permissions(path, fs::Permissions::from_mode(0o711))
                .map_err(|error| format!("{}: {error}", path.display()))?;
            Ok(())
        }
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn read_app_log_tail(
    config: &config::Config,
    username: &str,
    app: &str,
    max_chars: usize,
) -> String {
    const MAX_READ_BYTES: u64 = 64 * 1024;
    let root = match Dir::open(&config.app_log_dir) {
        Ok(root) => root,
        Err(error) => {
            eprintln!("app log tail: {error}");
            return String::new();
        }
    };
    let user = match root.child(username) {
        Ok(user) => user,
        Err(_) => return String::new(),
    };
    match user.read_tail(&format!("{app}.log"), MAX_READ_BYTES) {
        Ok(Some(bytes)) => {
            let text = String::from_utf8_lossy(&bytes);
            apps::tail_chars(&text, max_chars)
        }
        Ok(None) => String::new(),
        Err(error) => {
            eprintln!("app log tail for {username}/{app}: {error}");
            String::new()
        }
    }
}

fn sample_app_status(
    config: &config::Config,
    runner: &mut Runner,
    user: &store::User,
    app: &store::App,
    desired_running: bool,
    now: i64,
) -> Result<store::AppStatus, String> {
    let unit = names::app_service(&user.username, &app.name);
    let unit_path = config.systemd_unit_dir.join(&unit);
    let mut status = if runner.is_mock() {
        store::AppStatus {
            app_id: app.id,
            state: if desired_running {
                "active"
            } else {
                "inactive"
            }
            .to_string(),
            sub_state: if desired_running { "running" } else { "dead" }.to_string(),
            pid: if desired_running { 4242 } else { 0 },
            restarts: 0,
            result: "success".to_string(),
            exit_code: 0,
            memory_bytes: 0,
            tasks: 0,
            last_error: String::new(),
            log_tail: String::new(),
            updated_at: now,
        }
    } else if unit_path.exists() {
        let mut args = vec!["show".to_string(), unit, "--no-pager".to_string()];
        for property in [
            "ActiveState",
            "SubState",
            "MainPID",
            "NRestarts",
            "Result",
            "ExecMainStatus",
            "MemoryCurrent",
            "TasksCurrent",
        ] {
            args.push("-p".to_string());
            args.push(property.to_string());
        }
        if let Some(output) = runner.output("systemctl", &args)? {
            let parsed = apps::parse_systemctl_show(&output);
            store::AppStatus {
                app_id: app.id,
                state: parsed.state,
                sub_state: parsed.sub_state,
                pid: parsed.pid,
                restarts: parsed.restarts,
                result: parsed.result,
                exit_code: parsed.exit_code,
                memory_bytes: parsed.memory_bytes,
                tasks: parsed.tasks,
                last_error: String::new(),
                log_tail: String::new(),
                updated_at: now,
            }
        } else {
            store::AppStatus {
                app_id: app.id,
                state: "unknown".to_string(),
                sub_state: String::new(),
                result: String::new(),
                last_error: "systemctl show failed".to_string(),
                log_tail: String::new(),
                updated_at: now,
                ..store::AppStatus::default()
            }
        }
    } else {
        store::AppStatus {
            app_id: app.id,
            state: "inactive".to_string(),
            sub_state: "not-installed".to_string(),
            result: String::new(),
            updated_at: now,
            ..store::AppStatus::default()
        }
    };
    if status.state == "failed" {
        let result = if status.result.is_empty() {
            "failed"
        } else {
            status.result.as_str()
        };
        status.last_error = tls::short_error(&format!("{result} (exit {})", status.exit_code), 512);
    } else if desired_running && matches!(status.state.as_str(), "inactive" | "failed") {
        status.last_error = tls::short_error(
            &format!("service is {} ({})", status.state, status.sub_state),
            512,
        );
    }
    status.log_tail =
        read_app_log_tail(config, &user.username, &app.name, apps::APP_LOG_TAIL_CHARS);
    Ok(status)
}

#[allow(clippy::cognitive_complexity)]
fn sync_apps(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    user: &store::User,
    limits: &packages::EffectiveLimits,
    active: bool,
) -> Result<(), String> {
    let mut apps_list = store
        .user_apps(user.id)
        .map_err(|error| error.to_string())?;
    apps_list.sort_by_key(|app| app.id);
    let mut desired_ids = std::collections::BTreeSet::new();
    let mut unit_changed = false;
    let owner = if runner.is_mock() {
        None
    } else {
        Some((user.id as u32, user.id as u32))
    };
    if active && limits.max_apps > 0 {
        ensure_app_log_root(&config.app_log_dir, runner)?;
        let log_root = Dir::open(&config.app_log_dir)?;
        let log_owner = if runner.is_mock() { None } else { Some((0, 0)) };
        let user_logs = log_root.ensure_child(&user.username, 0o711, log_owner)?;
        for app in apps_list.iter().take(limits.max_apps as usize) {
            if !app.enabled || !app.autostart {
                continue;
            }
            let php_bin = if app.runtime == "php" {
                if !limits.php_enabled {
                    return Err(format!(
                        "app {}: PHP hosting is disabled for this user",
                        app.name
                    ));
                }
                Some(
                    apps::php_cli_bin(config, &limits.php)
                        .map_err(|error| format!("app {}: {error}", app.name))?,
                )
            } else {
                None
            };
            apps::app_argv_for(
                &user.username,
                &config.user_root,
                &app.runtime,
                &app.command,
                php_bin.as_deref(),
            )
            .map_err(|error| format!("app {}: {error}", app.name))?;
            desired_ids.insert(app.id);
            write_app_env_file(config, runner, user, app)?;
            user_logs.ensure_file(&format!("{}.log", app.name), 0o600, owner)?;
            let unit = names::app_service(&user.username, &app.name);
            let unit_path = config.systemd_unit_dir.join(&unit);
            let unit_text = plan::app_unit(user, app, config)?;
            if write_atomic_file(&unit_path, &unit_text, 0o644)? {
                // A newly written unit is not known to PID 1 until daemon-reload
                // completes; reload before enable --now.
                runner.exec("systemctl", &["daemon-reload".to_string()])?;
            }
            runner.exec(
                "systemctl",
                &["enable".into(), "--now".into(), unit.clone()],
            )?;
            let stamp = names::app_stamp(&config.run_dir, &user.username, &app.name);
            let stamp_value = app.updated_at.to_string();
            let previous = fs::read_to_string(&stamp).unwrap_or_default();
            if previous.trim().is_empty() {
                let _ = write_atomic_file(&stamp, &stamp_value, 0o644)?;
            } else if previous.trim() != stamp_value {
                runner.exec("systemctl", &["restart".into(), unit])?;
                let _ = write_atomic_file(&stamp, &stamp_value, 0o644)?;
            }
        }
    }
    for app in &apps_list {
        if desired_ids.contains(&app.id) {
            continue;
        }
        let unit = names::app_service(&user.username, &app.name);
        let unit_path = config.systemd_unit_dir.join(&unit);
        let feature_off = !active || limits.max_apps == 0 || !app.enabled || !app.autostart;
        if unit_path.exists() || runner.is_mock() {
            if feature_off && runner.is_mock() && !unit_path.exists() {
                // Do not emit disable calls for apps that were never created in
                // the mock filesystem and are not referenced at all.
                continue;
            }
            runner.exec_ok(
                "systemctl",
                &["disable".into(), "--now".into(), unit.clone()],
            );
            if (limits.max_apps == 0 || !app.enabled) && unit_path.exists() {
                remove_owned_file(&unit_path)?;
                unit_changed = true;
            }
        }
    }
    if unit_changed {
        runner.exec("systemctl", &["daemon-reload".to_string()])?;
    }
    let now = now();
    for app in &apps_list {
        let desired = desired_ids.contains(&app.id);
        let status = sample_app_status(config, runner, user, app, desired, now)?;
        store
            .upsert_app_status(&status)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn sync_all_app_statuses(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
) -> Result<(), String> {
    let now = now();
    for user in store.users().map_err(|error| error.to_string())? {
        let effective = user_effective_limits(store, &user)?;
        let apps = store
            .user_apps(user.id)
            .map_err(|error| error.to_string())?;
        for app in apps {
            let desired =
                user.state == "running" && effective.max_apps > 0 && app.enabled && app.autostart;
            let status = sample_app_status(config, runner, &user, &app, desired, now)?;
            store
                .upsert_app_status(&status)
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

struct DeployFailure {
    stage: &'static str,
    error: String,
    output: String,
}

fn deployment_working_dir(
    config: &config::Config,
    user: &store::User,
    app: &store::App,
) -> Result<PathBuf, String> {
    let home_path = names::home(&config.user_root, &user.username);
    let mut dir = Dir::open(&home_path)?;
    if app.working_dir != "." {
        for component in app.working_dir.split('/') {
            dir = dir
                .child(component)
                .map_err(|error| format!("working_dir {}: {error}", app.working_dir))?;
        }
    }
    drop(dir);
    Ok(if app.working_dir == "." {
        home_path
    } else {
        home_path.join(&app.working_dir)
    })
}

#[allow(clippy::cognitive_complexity)]
fn execute_app_deployment(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    user: &store::User,
    app: &store::App,
    job: &store::AppDeployment,
) -> Result<String, DeployFailure> {
    let fail = |stage: &'static str, error: String| DeployFailure {
        stage,
        error,
        output: String::new(),
    };
    if user.state != "running" {
        return Err(fail("preparing", "user is not running".to_string()));
    }
    let limits = user_effective_limits(store, user).map_err(|error| fail("preparing", error))?;
    if !limits.php_enabled {
        return Err(fail(
            "preparing",
            "PHP hosting is disabled for this user".to_string(),
        ));
    }
    if limits.max_apps == 0 {
        return Err(fail(
            "preparing",
            "app hosting is disabled for this user (max_apps is 0)".to_string(),
        ));
    }
    if app.runtime != "php" {
        return Err(fail(
            "preparing",
            "deploy is only supported for php runtime apps".to_string(),
        ));
    }
    if !app.enabled || !app.autostart {
        return Err(fail("preparing", "app is stopped".to_string()));
    }
    let php_bin = apps::php_cli_bin(config, &limits.php)
        .map_err(|error| fail("preparing", error.to_string()))?;
    apps::app_argv_for(
        &user.username,
        &config.user_root,
        &app.runtime,
        &app.command,
        Some(&php_bin),
    )
    .map_err(|error| fail("preparing", error.to_string()))?;
    let working_dir =
        deployment_working_dir(config, user, app).map_err(|error| fail("preparing", error))?;
    let env_file =
        write_app_env_file(config, runner, user, app).map_err(|error| fail("preparing", error))?;
    store
        .update_app_deployment_stage(job.id, "composer")
        .map_err(|error| fail("composer", error.to_string()))?;

    let uid =
        u32::try_from(user.id).map_err(|_| fail("composer", "invalid user id".to_string()))?;
    let unix_user = names::unix_user(&user.username);
    let home = names::home(&config.user_root, &user.username);
    let unit = format!("r3panel-deploy-{uid}-{}-{}", app.id, job.id);
    let mut args = vec![
        "--quiet".to_string(),
        "--wait".to_string(),
        "--pipe".to_string(),
        "--collect".to_string(),
        format!("--unit={unit}"),
        format!("--slice=user-{uid}.slice"),
        format!("--uid={unix_user}"),
        format!("--gid={unix_user}"),
        format!("--working-directory={}", working_dir.display()),
        format!("--property=EnvironmentFile={}", env_file.display()),
        format!("--setenv=HOME={}", home.display()),
        format!("--setenv=USER={unix_user}"),
        format!("--setenv=LOGNAME={unix_user}"),
        format!(
            "--setenv=COMPOSER_HOME={}",
            home.join(".composer").display()
        ),
        format!(
            "--setenv=COMPOSER_CACHE_DIR={}",
            home.join(".cache").join("composer").display()
        ),
        "--setenv=COMPOSER_NO_INTERACTION=1".to_string(),
        "--setenv=PATH=/usr/local/bin:/usr/bin:/bin".to_string(),
        format!("--property=RuntimeMaxSec={}", apps::DEPLOY_TIMEOUT_SECONDS),
    ];
    args.extend([
        config.composer_bin.clone(),
        "install".to_string(),
        "--no-dev".to_string(),
        "--no-interaction".to_string(),
        "--no-progress".to_string(),
        "--prefer-dist".to_string(),
        "--optimize-autoloader".to_string(),
    ]);
    let (success, output) =
        runner
            .run_capture(&config.systemd_run_bin, &args)
            .map_err(|error| DeployFailure {
                stage: "composer",
                error,
                output: String::new(),
            })?;
    if !success {
        return Err(DeployFailure {
            stage: "composer",
            error: "composer install failed".to_string(),
            output,
        });
    }
    Ok(output)
}

#[allow(clippy::cognitive_complexity)]
fn sync_app_deployments(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
) -> Result<(), String> {
    let now = now();
    let ids = store
        .recover_pending_app_deployments(now)
        .map_err(|error| error.to_string())?;
    for id in ids {
        let Some(job) = store
            .claim_app_deployment(id, now)
            .map_err(|error| error.to_string())?
        else {
            continue;
        };
        let app = match store
            .app_by_id(job.app_id)
            .map_err(|error| error.to_string())?
        {
            Some(app) if app.user_id == job.user_id => app,
            _ => {
                store
                    .fail_app_deployment(job.id, "preparing", "app no longer exists", "", now)
                    .map_err(|error| error.to_string())?;
                continue;
            }
        };
        let user = match store.user(job.user_id).map_err(|error| error.to_string())? {
            Some(user) => user,
            None => {
                store
                    .fail_app_deployment(job.id, "preparing", "user no longer exists", "", now)
                    .map_err(|error| error.to_string())?;
                continue;
            }
        };
        match execute_app_deployment(config, store, runner, &user, &app, &job) {
            Ok(output) => {
                let bounded = apps::tail_chars(&output, apps::DEPLOY_OUTPUT_LIMIT);
                store
                    .complete_app_deployment(job.id, &bounded, now)
                    .map_err(|error| error.to_string())?;
                if app.enabled && app.autostart && user.state == "running" {
                    let unit = names::app_service(&user.username, &app.name);
                    runner.exec_ok("systemctl", &["try-restart".into(), unit]);
                    if let Ok(limits) = user_effective_limits(store, &user) {
                        let desired = limits.max_apps > 0 && app.enabled && app.autostart;
                        if let Ok(status) =
                            sample_app_status(config, runner, &user, &app, desired, now)
                        {
                            let _ = store.upsert_app_status(&status);
                        }
                    }
                }
                let _ = store.audit(
                    None,
                    Some(user.id),
                    "app.deploy.completed",
                    &format!("job {} app {} {}", job.id, app.id, app.name),
                    now,
                );
                let _ = store.add_notification(
                    user.id,
                    "deploy",
                    "info",
                    &format!("Composer deploy for {} completed.", app.name),
                    now,
                );
            }
            Err(failure) => {
                let output = apps::tail_chars(&failure.output, apps::DEPLOY_OUTPUT_LIMIT);
                let error = tls::short_error(&failure.error, 512);
                eprintln!("app deployment {} failed: {error}", job.id);
                store
                    .fail_app_deployment(job.id, failure.stage, &error, &output, now)
                    .map_err(|error| error.to_string())?;
                let _ = store.audit(
                    None,
                    Some(user.id),
                    "app.deploy.failed",
                    &format!("job {} app {} {}: {error}", job.id, app.id, app.name),
                    now,
                );
                let _ = store.add_notification(
                    user.id,
                    "deploy",
                    "error",
                    &format!("Composer deploy for {} failed: {error}", app.name),
                    now,
                );
            }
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

fn run_command_capture(program: &str, args: &[String]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{program}: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "{program} {} failed ({}): {}",
            args.join(" "),
            output.status,
            tls::short_error(&stderr, 300)
        ));
    }
    String::from_utf8(output.stdout).map_err(|_| format!("{program} output is not UTF-8"))
}

fn run_tenant_command(
    program: &str,
    args: &[String],
    uid: u32,
    gid: u32,
    stdin: Option<&Path>,
    stdout: Option<&Path>,
) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args);
    command.uid(uid).gid(gid);
    if let Some(path) = stdin {
        let file =
            fs::File::open(path).map_err(|error| format!("open {}: {error}", path.display()))?;
        command.stdin(Stdio::from(file));
    } else {
        command.stdin(Stdio::null());
    }
    if let Some(path) = stdout {
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|error| format!("create {}: {error}", path.display()))?;
        command.stdout(Stdio::from(file));
    } else {
        command.stdout(Stdio::null());
    }
    command.stderr(Stdio::piped());
    let output = command
        .output()
        .map_err(|error| format!("{program}: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "{program} failed ({}): {}",
            output.status,
            tls::short_error(&stderr, 300)
        ));
    }
    Ok(())
}

fn run_tar_to_mysql(
    config: &config::Config,
    archive: &Path,
    member: &str,
    database: &str,
    username: &str,
    uid: u32,
    gid: u32,
) -> Result<(), String> {
    let mut tar = Command::new("tar")
        .args(["-xOzf"])
        .arg(archive)
        .arg(member)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("tar: {error}"))?;
    let Some(stdout) = tar.stdout.take() else {
        return Err("tar stdout pipe missing".to_string());
    };
    let mut mysql = Command::new(&config.mysql_bin);
    mysql
        .args(["--protocol=socket", "--user", username, database])
        .uid(uid)
        .gid(gid)
        .stdin(Stdio::from(stdout))
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mysql_child = match mysql.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = tar.kill();
            let _ = tar.wait();
            return Err(format!("mysql: {error}"));
        }
    };
    let tar_output = tar
        .wait_with_output()
        .map_err(|error| format!("tar wait: {error}"))?;
    let mysql_output = mysql_child
        .wait_with_output()
        .map_err(|error| format!("mysql wait: {error}"))?;
    if !tar_output.status.success() {
        return Err(format!(
            "tar extract {member} failed: {}",
            tls::short_error(&String::from_utf8_lossy(&tar_output.stderr), 300)
        ));
    }
    if !mysql_output.status.success() {
        return Err(format!(
            "database import {database} failed: {}",
            tls::short_error(&String::from_utf8_lossy(&mysql_output.stderr), 300)
        ));
    }
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn ensure_backup_dirs(home: &Path, uid: u32, gid: u32) -> Result<(PathBuf, PathBuf), String> {
    let metadata =
        fs::symlink_metadata(home).map_err(|error| format!("{}: {error}", home.display()))?;
    if !metadata.file_type().is_dir() || metadata.file_type().is_symlink() {
        return Err(format!("{} is not a directory", home.display()));
    }
    let state_dir = home.join(".r3panel");
    let backups_dir = state_dir.join("backups");
    for dir in [&state_dir, &backups_dir] {
        match fs::symlink_metadata(dir) {
            Ok(metadata) => {
                if !metadata.file_type().is_dir() || metadata.file_type().is_symlink() {
                    return Err(format!("{} is not a directory", dir.display()));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
            }
            Err(error) => return Err(format!("{}: {error}", dir.display())),
        }
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("{}: {error}", dir.display()))?;
        std::os::unix::fs::chown(dir, Some(uid), Some(gid))
            .map_err(|error| format!("{}: {error}", dir.display()))?;
    }
    Ok((state_dir, backups_dir))
}

fn resolve_user_regular_file(home: &Path, relative: &str) -> Result<PathBuf, String> {
    if !cfg!(test) {
        let metadata =
            fs::symlink_metadata(home).map_err(|error| format!("{}: {error}", home.display()))?;
        if !metadata.file_type().is_dir() || metadata.file_type().is_symlink() {
            return Err(format!("{} is not a directory", home.display()));
        }
    }
    let mut current = home.to_path_buf();
    for component in relative.split('/') {
        current.push(component);
        let metadata = fs::symlink_metadata(&current)
            .map_err(|error| format!("{}: {error}", current.display()))?;
        if metadata.file_type().is_symlink() {
            return Err(format!("{} is a symlink", current.display()));
        }
    }
    let metadata = fs::symlink_metadata(&current)
        .map_err(|error| format!("{}: {error}", current.display()))?;
    if !metadata.file_type().is_file() {
        return Err(format!("{} is not a regular file", current.display()));
    }
    Ok(current)
}

fn execute_backup_job(
    config: &config::Config,
    store: &mut store::Store,
    job: &store::AccountBackup,
) -> Result<(String, String, u64, String), String> {
    let user = store
        .user(job.user_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "user no longer exists".to_string())?;
    if matches!(user.state.as_str(), "deleting" | "deleted") {
        return Err("user is deleting or deleted".to_string());
    }
    let home = names::home(&config.user_root, &user.username);
    let uid = u32::try_from(user.id).map_err(|_| "invalid user id".to_string())?;
    let gid = uid;
    let (_, backups_dir) = ensure_backup_dirs(&home, uid, gid)?;
    let databases: Vec<String> = store
        .user_databases(user.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|database| database.state == "active")
        .map(|database| database.name)
        .collect();
    store
        .update_account_backup_progress(job.id, "preparing", 15)
        .map_err(|error| error.to_string())?;
    ensure_private_root_work(&config.backup_work_dir)?;
    let stage = config
        .backup_work_dir
        .join(format!("backup-{}-{}", job.id, now()));
    if stage.exists() {
        let _ = fs::remove_dir_all(&stage);
    }
    fs::create_dir(&stage).map_err(|error| format!("{}: {error}", stage.display()))?;
    fs::set_permissions(&stage, fs::Permissions::from_mode(0o700))
        .map_err(|error| format!("{}: {error}", stage.display()))?;
    let result = (|| -> Result<(String, String, u64, String), String> {
        let manifest = backups::manifest_json(&user.username, job.created_at, &databases)
            .map_err(|error| error.to_string())?;
        fs::write(stage.join("manifest.json"), manifest.as_bytes())
            .map_err(|error| format!("manifest: {error}"))?;
        fs::create_dir(stage.join("databases"))
            .map_err(|error| format!("databases staging dir: {error}"))?;
        store
            .update_account_backup_progress(job.id, "databases", 35)
            .map_err(|error| error.to_string())?;
        for database in &databases {
            let dump_path = stage.join("databases").join(format!("{database}.sql"));
            let args = vec![
                "--protocol=socket".to_string(),
                "--user".to_string(),
                user.username.clone(),
                "--single-transaction".to_string(),
                "--quick".to_string(),
                "--routines".to_string(),
                "--events".to_string(),
                "--hex-blob".to_string(),
                "--triggers".to_string(),
                database.clone(),
            ];
            run_tenant_command(
                &config.mysqldump_bin,
                &args,
                uid,
                gid,
                None,
                Some(&dump_path),
            )?;
            let metadata = fs::metadata(&dump_path)
                .map_err(|error| format!("{}: {error}", dump_path.display()))?;
            if metadata.len() == 0 {
                return Err(format!("database dump {database} is empty"));
            }
        }
        store
            .update_account_backup_progress(job.id, "files", 60)
            .map_err(|error| error.to_string())?;
        let relative = backups::archive_path_for_job(job.id, job.created_at);
        let _ = backups::normalize_archive_path(&relative).map_err(|error| error.to_string())?;
        let final_path = home.join(&relative);
        let temp_path = backups_dir.join(format!(".archive-{}.tmp", job.id));
        let _ = fs::remove_file(&temp_path);
        let tar_args = vec![
            "-czf".to_string(),
            temp_path.display().to_string(),
            "--exclude=./.r3panel".to_string(),
            "--transform=s#^\\./#home/#".to_string(),
            "-C".to_string(),
            stage.display().to_string(),
            "manifest.json".to_string(),
            "databases".to_string(),
            "-C".to_string(),
            home.display().to_string(),
            ".".to_string(),
        ];
        run_command_capture("tar", &tar_args)?;
        store
            .update_account_backup_progress(job.id, "checksum", 90)
            .map_err(|error| error.to_string())?;
        let size = fs::metadata(&temp_path)
            .map_err(|error| format!("{}: {error}", temp_path.display()))?
            .len();
        let checksum = sha256_file(&temp_path)?;
        fs::rename(&temp_path, &final_path)
            .map_err(|error| format!("{}: {error}", final_path.display()))?;
        fs::set_permissions(&final_path, fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("{}: {error}", final_path.display()))?;
        std::os::unix::fs::chown(&final_path, Some(uid), Some(gid))
            .map_err(|error| format!("{}: {error}", final_path.display()))?;
        let offsite =
            copy_backup_offsite(config, &user.username, &home, &relative, size, &checksum)?;
        Ok((relative, offsite, size, checksum))
    })();
    let _ = fs::remove_dir_all(&stage);
    result
}

fn ensure_private_root_work(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.file_type().is_dir() || metadata.file_type().is_symlink() {
                return Err(format!("{} is not a directory", path.display()));
            }
            if !cfg!(test) && metadata.uid() != 0 {
                return Err(format!("{} must be root-owned", path.display()));
            }
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(path).map_err(|error| format!("{}: {error}", path.display()))?;
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
        Err(error) => return Err(format!("{}: {error}", path.display())),
    }
    Ok(())
}

#[allow(clippy::cognitive_complexity)]
fn copy_backup_offsite(
    config: &config::Config,
    username: &str,
    home: &Path,
    relative: &str,
    size: u64,
    checksum: &str,
) -> Result<String, String> {
    if config.backup_offsite_dir.as_os_str().is_empty() {
        return Ok(String::new());
    }
    ensure_private_root_work(&config.backup_offsite_dir)?;
    let root = Dir::open(&config.backup_offsite_dir)?;
    let root_owner = if cfg!(test) { None } else { Some((0, 0)) };
    let user_dir = root.ensure_child(username, 0o700, root_owner)?;
    let home_dir = Dir::open(home)?;
    let state_dir = home_dir.child(".r3panel")?;
    let backups_dir = state_dir.child("backups")?;
    let source_name = Path::new(relative)
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "backup archive has no file name".to_string())?;
    let temporary = format!(".{source_name}.offsite.tmp");
    let copied = user_dir.copy_from(&backups_dir, source_name, &temporary, 0o600, root_owner)?;
    if copied != size {
        let _ = user_dir.remove_file(&temporary);
        return Err(format!(
            "offsite backup copy size mismatch: expected {size}, copied {copied}"
        ));
    }
    let temporary_path = config.backup_offsite_dir.join(username).join(&temporary);
    let offsite_checksum = match sha256_file(&temporary_path) {
        Ok(checksum) => checksum,
        Err(error) => {
            let _ = user_dir.remove_file(&temporary);
            return Err(error);
        }
    };
    if offsite_checksum != checksum {
        let _ = user_dir.remove_file(&temporary);
        return Err("offsite backup checksum verification failed".to_string());
    }
    user_dir.rename(&temporary, source_name)?;
    if config.backup_offsite_keep > 0 {
        let keep = config.backup_offsite_keep as usize;
        let mut copies: Vec<(i64, String)> = user_dir
            .entry_names()?
            .into_iter()
            .filter_map(|name| {
                if !name.ends_with(".tar.gz") {
                    return None;
                }
                let rest = name.strip_prefix("r3panel-backup-")?;
                let id = rest.split('-').next()?.parse::<i64>().ok()?;
                Some((id, name))
            })
            .collect();
        copies.sort();
        let remove_count = copies.len().saturating_sub(keep);
        for (_, name) in copies.into_iter().take(remove_count) {
            let _ = user_dir.remove_file(&name);
        }
    }
    let offsite_path = config.backup_offsite_dir.join(username).join(source_name);
    Ok(offsite_path.display().to_string())
}

fn execute_restore_job(
    config: &config::Config,
    store: &mut store::Store,
    job: &store::AccountBackup,
) -> Result<(String, String, u64, String), String> {
    let user = store
        .user(job.user_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "user no longer exists".to_string())?;
    if matches!(user.state.as_str(), "deleting" | "deleted") {
        return Err("user is deleting or deleted".to_string());
    }
    let relative =
        backups::normalize_archive_path(&job.archive_path).map_err(|error| error.to_string())?;
    let home = names::home(&config.user_root, &user.username);
    let uid = u32::try_from(user.id).map_err(|_| "invalid user id".to_string())?;
    let gid = uid;
    let archive = resolve_user_regular_file(&home, &relative)?;
    store
        .update_account_backup_progress(job.id, "validating", 15)
        .map_err(|error| error.to_string())?;
    let manifest_text = run_command_capture(
        "tar",
        &[
            "-xOzf".to_string(),
            archive.display().to_string(),
            "manifest.json".to_string(),
        ],
    )?;
    let manifest: Value =
        serde_json::from_str(&manifest_text).map_err(|_| "backup manifest is not valid JSON")?;
    let manifest_databases =
        backups::validate_manifest(&manifest, &user.username).map_err(|error| error.to_string())?;
    let listing = run_command_capture("tar", &["-tzf".to_string(), archive.display().to_string()])?;
    let archive_database_files =
        backups::validate_archive_listing(&listing).map_err(|error| error.to_string())?;
    let mut expected_files: Vec<String> = manifest_databases
        .iter()
        .map(|name| format!("{name}.sql"))
        .collect();
    expected_files.sort();
    if archive_database_files != expected_files {
        return Err("archive database files do not match its manifest".to_string());
    }
    let active_databases: std::collections::BTreeSet<String> = store
        .user_databases(user.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|database| database.state == "active")
        .map(|database| database.name)
        .collect();
    for database in &manifest_databases {
        backups::validate_account_database(&user.username, database)
            .map_err(|error| error.to_string())?;
        if !active_databases.contains(database) {
            return Err(format!(
                "database {database} from the archive is not an active database for this account"
            ));
        }
    }
    store
        .update_account_backup_progress(job.id, "restoring_files", 35)
        .map_err(|error| error.to_string())?;
    let extract_args = vec![
        "-xzf".to_string(),
        archive.display().to_string(),
        "-C".to_string(),
        home.display().to_string(),
        "--strip-components=1".to_string(),
        "--no-same-owner".to_string(),
        "--no-same-permissions".to_string(),
        "--no-overwrite-dir".to_string(),
        "--wildcards".to_string(),
        "home/*".to_string(),
    ];
    run_tenant_command("tar", &extract_args, uid, gid, None, None)?;
    store
        .update_account_backup_progress(job.id, "importing_databases", 75)
        .map_err(|error| error.to_string())?;
    for database in &manifest_databases {
        run_tar_to_mysql(
            config,
            &archive,
            &format!("databases/{database}.sql"),
            database,
            &user.username,
            uid,
            gid,
        )?;
    }
    store
        .update_account_backup_progress(job.id, "checksum", 95)
        .map_err(|error| error.to_string())?;
    let size = fs::metadata(&archive)
        .map_err(|error| format!("{}: {error}", archive.display()))?
        .len();
    let checksum = sha256_file(&archive)?;
    Ok((relative, String::new(), size, checksum))
}

fn sync_backup_jobs(config: &config::Config, store: &mut store::Store) -> Result<(), String> {
    let now = now();
    if config.backup_schedule_hours > 0 {
        let interval = i64::try_from(config.backup_schedule_hours)
            .unwrap_or(i64::MAX)
            .saturating_mul(3_600);
        let scheduled = store
            .schedule_due_account_backups(interval, now)
            .map_err(|error| error.to_string())?;
        for job in scheduled {
            let _ = store.audit(
                None,
                Some(job.user_id),
                "backup.scheduled",
                &format!(
                    "job {} interval_hours={}",
                    job.id, config.backup_schedule_hours
                ),
                now,
            );
        }
    }
    let ids = store
        .recover_pending_account_backups(now)
        .map_err(|error| error.to_string())?;
    for id in ids {
        let Some(job) = store
            .claim_account_backup(id, now)
            .map_err(|error| error.to_string())?
        else {
            continue;
        };
        let result = match job.operation.as_str() {
            "backup" => execute_backup_job(config, store, &job),
            "restore" => execute_restore_job(config, store, &job),
            other => Err(format!("unknown backup operation {other}")),
        };
        match result {
            Ok((path, offsite, size, checksum)) => {
                store
                    .complete_account_backup(job.id, &path, &offsite, size, &checksum, now)
                    .map_err(|error| error.to_string())?;
                let _ = store.audit(
                    None,
                    Some(job.user_id),
                    "backup.completed",
                    &format!("job {} {} bytes={size} {path}", job.id, job.operation),
                    now,
                );
                let _ = store.add_notification(
                    job.user_id,
                    "backup",
                    "info",
                    &format!(
                        "Account {} job #{} completed ({} bytes).",
                        job.operation, job.id, size
                    ),
                    now,
                );
            }
            Err(error) => {
                let short = tls::short_error(&error, 512);
                eprintln!("backup job {} failed: {short}", job.id);
                store
                    .fail_account_backup(job.id, "failed", &short, now)
                    .map_err(|error| error.to_string())?;
                let _ = store.audit(
                    None,
                    Some(job.user_id),
                    "backup.failed",
                    &format!("job {} {}: {short}", job.id, job.operation),
                    now,
                );
                let _ = store.add_notification(
                    job.user_id,
                    "backup",
                    "error",
                    &format!("Account {} job #{} failed: {short}", job.operation, job.id),
                    now,
                );
            }
        }
    }
    Ok(())
}

fn rotate_log_dir(config: &config::Config, dir: &Path, now: i64) -> Result<u64, String> {
    let max_bytes = config.log_max_mb.saturating_mul(1024 * 1024);
    let retention_cutoff = now.saturating_sub(config.log_retention_days.saturating_mul(86_400));
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(format!("{}: {error}", dir.display())),
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.ends_with(".log") && !name.ends_with(".log.1") {
            continue;
        }
        let path = entry.path();
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
            continue;
        }
        if name.ends_with(".log.1") {
            let modified = metadata.mtime();
            if modified < retention_cutoff {
                let _ = fs::remove_file(&path);
            }
            continue;
        }
        if metadata.len() > max_bytes {
            let rotated = dir.join(format!("{name}.1"));
            let _ = fs::remove_file(&rotated);
            if let Err(error) = fs::rename(&path, &rotated) {
                return Err(format!("rotate {}: {error}", path.display()));
            }
        }
    }
    let mut total = 0_u64;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let metadata = match fs::symlink_metadata(entry.path()) {
                Ok(metadata) => metadata,
                Err(_) => continue,
            };
            if metadata.file_type().is_file() && !metadata.file_type().is_symlink() {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    Ok(total)
}

fn sync_usage(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
) -> Result<(), String> {
    if runner.is_mock() {
        return Ok(());
    }
    let now = now();
    let db_query = "SELECT table_schema, COALESCE(SUM(data_length + index_length), 0) \
FROM information_schema.tables GROUP BY table_schema";
    let db_output = runner
        .output(
            &config.mysql_bin,
            &[
                "--protocol=socket".into(),
                "-uroot".into(),
                "-N".into(),
                "-B".into(),
                "-e".into(),
                db_query.into(),
            ],
        )?
        .ok_or_else(|| "database size query failed".to_string())?;
    for user in store.users().map_err(|error| error.to_string())? {
        if matches!(user.state.as_str(), "deleted" | "deleting") {
            continue;
        }
        let home = names::home(&config.user_root, &user.username);
        let disk_bytes = run_command_capture("du", &["-sk".into(), home.display().to_string()])
            .ok()
            .and_then(|output| usage::parse_du_kib(&output))
            .unwrap_or(0);
        let sized = usage::parse_database_sizes(&db_output, &user.username);
        let size_map: std::collections::BTreeMap<&str, u64> = sized
            .iter()
            .map(|(name, bytes)| (name.as_str(), *bytes))
            .collect();
        let databases = store
            .user_databases(user.id)
            .map_err(|error| error.to_string())?;
        let mut active = Vec::new();
        let mut database_bytes = 0_u64;
        for database in &databases {
            let bytes = if database.state == "active" {
                let value = size_map.get(database.name.as_str()).copied().unwrap_or(0);
                database_bytes = database_bytes.saturating_add(value);
                active.push((database.name.clone(), database.password_user));
                value
            } else {
                0
            };
            store
                .set_database_size(database.id, bytes)
                .map_err(|error| error.to_string())?;
        }
        let app_log_bytes = rotate_log_dir(
            config,
            &names::app_log_dir(&config.app_log_dir, &user.username),
            now,
        )?;
        let cron_log_bytes = rotate_log_dir(config, &home.join("logs").join("cron"), now)?;
        let uid = u32::try_from(user.id).map_err(|_| "invalid user id".to_string())?;
        let cgroup = PathBuf::from("/sys/fs/cgroup/user.slice").join(format!("user-{uid}.slice"));
        let counters = usage::CgroupCounters {
            cpu_usage_usec: usage::parse_cpu_stat(
                &fs::read_to_string(cgroup.join("cpu.stat")).unwrap_or_default(),
            ),
            memory_bytes: usage::parse_cgroup_u64(
                &fs::read_to_string(cgroup.join("memory.current")).unwrap_or_default(),
            ),
            tasks: usage::parse_cgroup_u64(
                &fs::read_to_string(cgroup.join("pids.current")).unwrap_or_default(),
            ),
            io_read_bytes: usage::parse_io_stat(
                &fs::read_to_string(cgroup.join("io.stat")).unwrap_or_default(),
            )
            .0,
            io_write_bytes: usage::parse_io_stat(
                &fs::read_to_string(cgroup.join("io.stat")).unwrap_or_default(),
            )
            .1,
        };
        let effective = user_effective_limits(store, &user)?;
        let quota_bytes = effective.quota_mb.saturating_mul(1024 * 1024);
        let total_bytes = disk_bytes.saturating_add(database_bytes);
        let over_quota = quota_bytes > 0 && total_bytes > quota_bytes;
        let previous = store
            .user_usage(user.id)
            .map_err(|error| error.to_string())?;
        let previous_over = previous
            .as_ref()
            .is_some_and(|snapshot| snapshot.database_over_quota);
        let enforce_quota = user.state != "suspended";
        let database_over_quota = over_quota && !active.is_empty();
        if enforce_quota && !active.is_empty() && (database_over_quota || previous_over) {
            let mut validated = Vec::new();
            for (name, password_user) in &active {
                let name = databases::validate_stored_name(&user.username, name)
                    .map_err(|error| error.to_string())?;
                validated.push((name, *password_user));
            }
            runner.sql(&plan::database_quota_grants_sql(
                &user.username,
                &validated,
                database_over_quota,
            ))?;
        }
        if enforce_quota && database_over_quota != previous_over && !active.is_empty() {
            let detail = if database_over_quota {
                format!(
                    "database writes restricted: total={} quota={}",
                    total_bytes, quota_bytes
                )
            } else {
                "database writes restored after quota change".to_string()
            };
            let _ = store.audit(None, Some(user.id), "quota.database", &detail, now);
            let _ = store.add_notification(
                user.id,
                "quota",
                if database_over_quota { "warning" } else { "info" },
                if database_over_quota {
                    "Account is over its combined disk/database quota; database writes are restricted."
                } else {
                    "Account is back under its combined disk/database quota; database writes were restored."
                },
                now,
            );
        }
        store
            .upsert_user_usage(&store::UserUsage {
                user_id: user.id,
                disk_bytes,
                database_bytes,
                database_over_quota,
                cpu_usage_usec: counters.cpu_usage_usec,
                memory_bytes: counters.memory_bytes,
                tasks: counters.tasks,
                io_read_bytes: counters.io_read_bytes,
                io_write_bytes: counters.io_write_bytes,
                app_log_bytes,
                cron_log_bytes,
                updated_at: now,
            })
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

const ACME_RETRY_SECONDS: i64 = 3600;

fn ensure_private_dir(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.file_type().is_dir() || metadata.file_type().is_symlink() {
                return Err(format!("{} is not a directory", path.display()));
            }
            if !cfg!(test) && (metadata.uid() != 0 || metadata.permissions().mode() & 0o022 != 0) {
                return Err(format!(
                    "{} must be root-owned and not group/other writable",
                    path.display()
                ));
            }
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(path).map_err(|error| format!("{}: {error}", path.display()))?;
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
        Err(error) => return Err(format!("{}: {error}", path.display())),
    }
    Ok(())
}

fn read_regular(path: &Path, label: &str) -> Result<Vec<u8>, String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("{label} {}: {error}", path.display()))?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(format!("{label} {} is not a regular file", path.display()));
    }
    let bytes = fs::read(path).map_err(|error| format!("{label} {}: {error}", path.display()))?;
    if bytes.is_empty() {
        return Err(format!("{label} {} is empty", path.display()));
    }
    Ok(bytes)
}

fn write_temp_file(dir: &Path, name: &str, mode: u32, bytes: &[u8]) -> Result<PathBuf, String> {
    let path = dir.join(name);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    file.write_all(bytes)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    file.sync_all()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(mode))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(path)
}

fn install_cert_pair(dir: &Path, cert: &[u8], key: &[u8]) -> Result<(), String> {
    ensure_private_dir(dir)?;
    for stale in [".cert.tmp", ".key.tmp"] {
        let _ = fs::remove_file(dir.join(stale));
    }
    let cert_tmp = write_temp_file(dir, ".cert.tmp", 0o644, cert)?;
    let key_tmp = match write_temp_file(dir, ".key.tmp", 0o600, key) {
        Ok(path) => path,
        Err(error) => {
            let _ = fs::remove_file(&cert_tmp);
            return Err(error);
        }
    };
    if let Err(error) = fs::rename(&cert_tmp, dir.join("cert.pem")) {
        let _ = fs::remove_file(&cert_tmp);
        let _ = fs::remove_file(&key_tmp);
        return Err(format!("{}: {error}", dir.join("cert.pem").display()));
    }
    if let Err(error) = fs::rename(&key_tmp, dir.join("key.pem")) {
        let _ = fs::remove_file(&key_tmp);
        return Err(format!("{}: {error}", dir.join("key.pem").display()));
    }
    fs::set_permissions(dir.join("cert.pem"), fs::Permissions::from_mode(0o644))
        .map_err(|error| format!("{}: {error}", dir.join("cert.pem").display()))?;
    fs::set_permissions(dir.join("key.pem"), fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("{}: {error}", dir.join("key.pem").display()))?;
    Ok(())
}

fn certificate_expiry(
    config: &config::Config,
    runner: &mut Runner,
    cert_path: &Path,
) -> Option<i64> {
    let output = runner
        .output(
            &config.openssl_bin,
            &[
                "x509".into(),
                "-in".into(),
                cert_path.display().to_string(),
                "-noout".into(),
                "-enddate".into(),
            ],
        )
        .ok()
        .flatten()?;
    tls::parse_openssl_enddate(&output)
}

fn issue_domain_certificate(
    config: &config::Config,
    runner: &mut Runner,
    host: &str,
) -> Result<i64, String> {
    if !config.acme_enabled {
        return Err("automatic TLS is disabled on this host".to_string());
    }
    let email = hosting::validate_email(&config.acme_email).map_err(|error| error.to_string())?;
    if email.is_empty() {
        return Err("acme_email is not configured".to_string());
    }
    if tls::is_wildcard(host) {
        return Err("wildcard TLS requires DNS-01 and is not supported".to_string());
    }
    ensure_private_dir(&config.acme_state_dir)?;
    if !config.acme_www_dir.is_dir() {
        return Err(format!(
            "ACME webroot {} is missing",
            config.acme_www_dir.display()
        ));
    }
    let state_dir = config
        .acme_state_dir
        .join("domains")
        .join(names::tls_domain_id(host));
    ensure_private_dir(&state_dir)?;
    let args = tls::lego_args(config, host, &state_dir);
    runner
        .exec(&config.acme_lego_bin, &args)
        .map_err(|error| format!("acme: {error}"))?;
    let cert_src = state_dir.join("certificates").join(format!("{host}.crt"));
    let key_src = state_dir.join("certificates").join(format!("{host}.key"));
    let cert_bytes = read_regular(&cert_src, "ACME certificate")?;
    let key_bytes = read_regular(&key_src, "ACME private key")?;
    runner
        .exec(
            &config.openssl_bin,
            &[
                "x509".into(),
                "-in".into(),
                cert_src.display().to_string(),
                "-checkend".into(),
                "0".into(),
                "-noout".into(),
            ],
        )
        .map_err(|error| format!("certificate validation: {error}"))?;
    runner
        .exec(
            &config.openssl_bin,
            &[
                "pkey".into(),
                "-in".into(),
                key_src.display().to_string(),
                "-noout".into(),
            ],
        )
        .map_err(|error| format!("private key validation: {error}"))?;
    let cert_pub = runner
        .output(
            &config.openssl_bin,
            &[
                "x509".into(),
                "-in".into(),
                cert_src.display().to_string(),
                "-pubkey".into(),
                "-noout".into(),
            ],
        )?
        .ok_or_else(|| "could not read certificate public key".to_string())?;
    let key_pub = runner
        .output(
            &config.openssl_bin,
            &[
                "pkey".into(),
                "-in".into(),
                key_src.display().to_string(),
                "-pubout".into(),
            ],
        )?
        .ok_or_else(|| "could not read private key public key".to_string())?;
    if cert_pub.trim() != key_pub.trim() {
        return Err("ACME certificate and private key do not match".to_string());
    }
    let expiry = certificate_expiry(config, runner, &cert_src)
        .ok_or_else(|| "could not parse certificate expiry".to_string())?;
    if expiry <= now() {
        return Err("ACME certificate is already expired".to_string());
    }
    let target = config.tls_domains_dir.join(names::tls_domain_id(host));
    install_cert_pair(&target, &cert_bytes, &key_bytes)?;
    Ok(expiry)
}

#[allow(clippy::cognitive_complexity)]
fn install_custom_certificate(
    config: &config::Config,
    runner: &mut Runner,
    host: &str,
    cert: &[u8],
    key: &[u8],
) -> Result<i64, String> {
    let dir = config.tls_domains_dir.join(names::tls_domain_id(host));
    ensure_private_dir(&dir)?;
    let cert_tmp = dir.join(".custom-cert.tmp");
    let key_tmp = dir.join(".custom-key.tmp");
    let _ = fs::remove_file(&cert_tmp);
    let _ = fs::remove_file(&key_tmp);
    let cert_path = write_temp_file(&dir, ".custom-cert.tmp", 0o600, cert)?;
    let key_path = match write_temp_file(&dir, ".custom-key.tmp", 0o600, key) {
        Ok(path) => path,
        Err(error) => {
            let _ = fs::remove_file(&cert_path);
            return Err(error);
        }
    };
    let validation = (|| -> Result<i64, String> {
        let cert_text = cert_path.display().to_string();
        let key_text = key_path.display().to_string();
        runner.exec(
            &config.openssl_bin,
            &[
                "x509".into(),
                "-in".into(),
                cert_text.clone(),
                "-noout".into(),
                "-checkend".into(),
                "0".into(),
            ],
        )?;
        runner.exec(
            &config.openssl_bin,
            &[
                "pkey".into(),
                "-in".into(),
                key_text.clone(),
                "-noout".into(),
            ],
        )?;
        runner.exec(
            &config.openssl_bin,
            &[
                "x509".into(),
                "-in".into(),
                cert_text.clone(),
                "-noout".into(),
                "-checkhost".into(),
                host.to_string(),
            ],
        )?;
        let cert_pub = runner
            .output(
                &config.openssl_bin,
                &[
                    "x509".into(),
                    "-in".into(),
                    cert_text,
                    "-pubkey".into(),
                    "-noout".into(),
                ],
            )?
            .ok_or_else(|| "could not read certificate public key".to_string())?;
        let key_pub = runner
            .output(
                &config.openssl_bin,
                &["pkey".into(), "-in".into(), key_text, "-pubout".into()],
            )?
            .ok_or_else(|| "could not read private key public key".to_string())?;
        if cert_pub.trim() != key_pub.trim() {
            return Err("certificate and private key do not match".to_string());
        }
        let expiry = certificate_expiry(config, runner, &cert_path)
            .ok_or_else(|| "could not parse certificate expiry".to_string())?;
        if expiry <= now() {
            return Err("certificate is already expired".to_string());
        }
        Ok(expiry)
    })();
    let expiry = match validation {
        Ok(expiry) => expiry,
        Err(error) => {
            let _ = fs::remove_file(&cert_path);
            let _ = fs::remove_file(&key_path);
            return Err(error);
        }
    };
    if let Err(error) = fs::rename(&cert_path, dir.join("cert.pem")) {
        let _ = fs::remove_file(&cert_path);
        let _ = fs::remove_file(&key_path);
        return Err(format!("{}: {error}", dir.join("cert.pem").display()));
    }
    if let Err(error) = fs::rename(&key_path, dir.join("key.pem")) {
        let _ = fs::remove_file(&key_path);
        return Err(format!("{}: {error}", dir.join("key.pem").display()));
    }
    fs::set_permissions(dir.join("cert.pem"), fs::Permissions::from_mode(0o644))
        .map_err(|error| format!("{}: {error}", dir.join("cert.pem").display()))?;
    fs::set_permissions(dir.join("key.pem"), fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("{}: {error}", dir.join("key.pem").display()))?;
    Ok(expiry)
}

fn cleanup_tls_dirs(config: &config::Config, keep: &std::collections::BTreeSet<String>) {
    let entries = match fs::read_dir(&config.tls_domains_dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if keep.contains(name) {
            continue;
        }
        let path = entry.path();
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() {
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
}

#[allow(clippy::cognitive_complexity)]
fn sync_tls(
    config: &config::Config,
    store: &mut store::Store,
    runner: &mut Runner,
    verified: &verified::Verified,
) -> Result<bool, String> {
    let domains = store.domains().map_err(|error| error.to_string())?;
    let users: std::collections::HashMap<i64, store::User> = store
        .users()
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|user| (user.id, user))
        .collect();
    let now = now();
    let renew_seconds = config.acme_renew_days.saturating_mul(86_400);
    let mut changed = false;
    let mut active_sites = Vec::new();
    let mut keep_dirs = std::collections::BTreeSet::new();
    if !cfg!(test) {
        ensure_private_dir(&config.tls_domains_dir)?;
    } else if !config.tls_domains_dir.exists() {
        fs::create_dir_all(&config.tls_domains_dir)
            .map_err(|error| format!("{}: {error}", config.tls_domains_dir.display()))?;
    }
    for domain in &domains {
        let suspended = users
            .get(&domain.user_id)
            .is_some_and(|user| user.state == "suspended");
        if domain.tls_mode == "off" {
            if domain.tls_status != "disabled"
                || domain.tls_expires_at.is_some()
                || domain.tls_checked_at.is_some()
                || !domain.tls_error.is_empty()
            {
                store
                    .update_domain_tls(&domain.host, "off", "disabled", None, None, "")
                    .map_err(|error| error.to_string())?;
                changed = true;
            }
            continue;
        }
        if suspended {
            continue;
        }
        let id = names::tls_domain_id(&domain.host);
        keep_dirs.insert(id.clone());
        let dir = config.tls_domains_dir.join(&id);
        let cert_path = dir.join("cert.pem");
        let key_path = dir.join("key.pem");
        if let Some(sealed) = store
            .domain_custom_tls(&domain.host)
            .map_err(|error| error.to_string())?
        {
            let verified_ok = verified
                .get(&domain.host)
                .map_err(|error| error.to_string())?
                .is_some_and(|entry| {
                    entry.tenant_id == domain.user_id && entry.token == domain.token
                });
            let outcome = (|| -> Result<i64, String> {
                let secret_key = secrets::SecretKey::load(&config.state_dir)
                    .map_err(|error| error.to_string())?;
                let plaintext = secret_key
                    .open(&tls::custom_tls_aad(&domain.host), &sealed)
                    .map_err(|error| error.to_string())?;
                let bundle: Value = serde_json::from_str(&plaintext)
                    .map_err(|_| "sealed certificate bundle is invalid".to_string())?;
                let cert = bundle
                    .get("cert")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "sealed certificate bundle has no cert".to_string())?;
                let key = bundle
                    .get("key")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "sealed certificate bundle has no key".to_string())?;
                install_custom_certificate(
                    config,
                    runner,
                    &domain.host,
                    cert.as_bytes(),
                    key.as_bytes(),
                )
            })();
            let (status, expires, error) = match outcome {
                Ok(expiry) => ("active".to_string(), Some(expiry), String::new()),
                Err(failure) => ("error".to_string(), None, tls::short_error(&failure, 512)),
            };
            let unchanged = status == domain.tls_status
                && expires == domain.tls_expires_at
                && error == domain.tls_error;
            let checked = if unchanged {
                domain.tls_checked_at
            } else {
                Some(now)
            };
            if status == "active" && verified_ok && cert_path.is_file() && key_path.is_file() {
                active_sites.push(plan::TlsSite {
                    host: domain.host.clone(),
                    cert_path,
                    key_path,
                });
            }
            if !unchanged || checked != domain.tls_checked_at {
                store
                    .update_domain_tls(
                        &domain.host,
                        &domain.tls_mode,
                        &status,
                        expires,
                        checked,
                        &error,
                    )
                    .map_err(|error| error.to_string())?;
                if status != domain.tls_status {
                    let action = match status.as_str() {
                        "active" => "domain.tls.active",
                        "error" => "domain.tls.error",
                        _ => "domain.tls.pending",
                    };
                    let detail = if error.is_empty() {
                        domain.host.clone()
                    } else {
                        format!("{}: {}", domain.host, error)
                    };
                    store
                        .audit(None, Some(domain.user_id), action, &detail, now)
                        .map_err(|error| error.to_string())?;
                }
                changed = true;
            }
            continue;
        }
        let existing_expiry = if cert_path.is_file() && key_path.is_file() {
            certificate_expiry(config, runner, &cert_path)
        } else {
            None
        };
        let cert_ok = existing_expiry.is_some_and(|expiry| expiry > now);
        let verified_ok = verified
            .get(&domain.host)
            .map_err(|error| error.to_string())?
            .is_some_and(|entry| entry.tenant_id == domain.user_id && entry.token == domain.token);
        let mut status = domain.tls_status.clone();
        let mut expires = existing_expiry;
        let mut checked = domain.tls_checked_at;
        let mut error = domain.tls_error.clone();
        if !verified_ok {
            if cert_ok {
                status = "active".to_string();
            } else {
                status = "pending".to_string();
                expires = None;
                error.clear();
            }
        } else {
            let renew_due =
                existing_expiry.is_none_or(|expiry| expiry <= now.saturating_add(renew_seconds));
            let retry_due = checked.is_none_or(|at| now.saturating_sub(at) >= ACME_RETRY_SECONDS);
            if (!cert_ok || renew_due) && retry_due {
                match issue_domain_certificate(config, runner, &domain.host) {
                    Ok(expiry) => {
                        status = "active".to_string();
                        expires = Some(expiry);
                        checked = Some(now);
                        error.clear();
                    }
                    Err(failure) => {
                        let short = tls::short_error(&failure, 512);
                        eprintln!("domain {}: {short}", domain.host);
                        checked = Some(now);
                        if cert_ok {
                            status = "active".to_string();
                            expires = existing_expiry;
                            error = short;
                        } else {
                            status = "error".to_string();
                            expires = None;
                            error = short;
                        }
                    }
                }
            } else if cert_ok {
                status = "active".to_string();
            } else if status != "error" {
                status = "pending".to_string();
            }
        }
        if status == "active" && verified_ok && cert_path.is_file() && key_path.is_file() {
            active_sites.push(plan::TlsSite {
                host: domain.host.clone(),
                cert_path: cert_path.clone(),
                key_path: key_path.clone(),
            });
        } else if status == "active" && !cert_ok {
            status = "pending".to_string();
            expires = None;
        }
        if status != domain.tls_status
            || expires != domain.tls_expires_at
            || checked != domain.tls_checked_at
            || error != domain.tls_error
        {
            store
                .update_domain_tls(
                    &domain.host,
                    &domain.tls_mode,
                    &status,
                    expires,
                    checked,
                    &error,
                )
                .map_err(|error| error.to_string())?;
            if status != domain.tls_status {
                let action = match status.as_str() {
                    "active" => "domain.tls.active",
                    "error" => "domain.tls.error",
                    _ => "domain.tls.pending",
                };
                let detail = if error.is_empty() {
                    domain.host.clone()
                } else {
                    format!("{}: {}", domain.host, error)
                };
                store
                    .audit(None, Some(domain.user_id), action, &detail, now)
                    .map_err(|error| error.to_string())?;
            }
            changed = true;
        }
    }
    cleanup_tls_dirs(config, &keep_dirs);
    let rendered = plan::render_tls_conf(&active_sites, config)?;
    let current = fs::read_to_string(&config.nginx_tls_conf).unwrap_or_default();
    if current != rendered {
        map::write(&config.nginx_tls_conf, &rendered)
            .map_err(|error| format!("{}: {error}", config.nginx_tls_conf.display()))?;
        changed = true;
    }
    Ok(changed)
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
    let mut limits = std::collections::HashMap::new();
    for user in users.values() {
        if matches!(user.state.as_str(), "deleted" | "deleting" | "suspended") {
            continue;
        }
        limits.insert(user.id, user_effective_limits(store, user)?);
    }
    let apps: std::collections::HashMap<i64, store::App> = store
        .apps()
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|app| (app.id, app))
        .collect();
    let domains = store.domains().map_err(|error| error.to_string())?;
    let routes = store
        .domain_path_routes(None)
        .map_err(|error| error.to_string())?;
    let mut rows = Vec::new();
    let mut routed_domains = std::collections::HashMap::new();
    for domain in &domains {
        let Some(entry) = verified.get(&domain.host)? else {
            continue;
        };
        if entry.tenant_id != domain.user_id || entry.token != domain.token {
            continue;
        }
        let Some(owner) = users.get(&domain.user_id) else {
            continue;
        };
        if matches!(owner.state.as_str(), "deleted" | "deleting" | "suspended") {
            continue;
        }
        let Some(limit) = limits.get(&owner.id) else {
            continue;
        };
        if limit.max_domains == 0 {
            continue;
        }
        let uid = u32::try_from(owner.id)
            .map_err(|_| format!("user {} id {} is not a valid uid", owner.username, owner.id))?;
        let rate_bytes = u64::from(limit.bandwidth_rate_kbps) * 1024;
        let https_redirect = domain.tls_mode == "redirect" && domain.tls_status == "active";
        let web_path = domains::normalize_web_path(&domain.web_path)
            .map_err(|error| format!("domain {}: {error}", domain.host))?;
        let row = match domain.target_kind.as_str() {
            "php" => {
                if !limit.php_enabled {
                    continue;
                }
                if !config.php_versions.contains(&domain.php) {
                    return Err(format!(
                        "domain {} PHP version {} is not configured",
                        domain.host, domain.php
                    ));
                }
                let settings = php::validate_settings_json(&domain.php_settings_json)
                    .map_err(|error| format!("domain {}: {error}", domain.host))?;
                let extensions = php::validate_extensions_json(
                    &domain.php_extensions_json,
                    &limit.php_mode,
                    &domain.php,
                )
                .map_err(|error| format!("domain {}: {error}", domain.host))?;
                let _ = extensions;
                let php_value = php::render_php_value(&settings)
                    .map_err(|error| format!("domain {}: {error}", domain.host))?;
                let socket = names::php_socket(
                    Path::new(names::PHP_SOCKET_DIR),
                    &owner.username,
                    &domain.php,
                )
                .display()
                .to_string();
                map::MapRow {
                    host: domain.host.clone(),
                    uid,
                    username: owner.username.clone(),
                    kind: "php".to_string(),
                    web_path,
                    socket,
                    proxy: String::new(),
                    spa: false,
                    php_value,
                    rate: rate_bytes,
                    https_redirect,
                }
            }
            "static" => map::MapRow {
                host: domain.host.clone(),
                uid,
                username: owner.username.clone(),
                kind: "static".to_string(),
                web_path,
                socket: String::new(),
                proxy: String::new(),
                spa: domain.spa_fallback,
                php_value: String::new(),
                rate: rate_bytes,
                https_redirect,
            },
            "app" => {
                if limit.max_apps == 0 {
                    continue;
                }
                let mut port = domain.target_port;
                if let Some(app_id) = domain.app_id {
                    let app = apps
                        .get(&app_id)
                        .filter(|app| app.user_id == owner.id)
                        .ok_or_else(|| format!("domain {} app {app_id} is missing", domain.host))?;
                    if port.is_none() {
                        port = app.port;
                    }
                }
                let Some(port) = port else {
                    return Err(format!("domain {} app target has no port", domain.host));
                };
                let subnet = names::veth_subnet(uid);
                map::MapRow {
                    host: domain.host.clone(),
                    uid,
                    username: owner.username.clone(),
                    kind: "app".to_string(),
                    web_path,
                    socket: String::new(),
                    proxy: format!("http://{}:{port}", subnet.user_ip),
                    spa: false,
                    php_value: String::new(),
                    rate: rate_bytes,
                    https_redirect,
                }
            }
            other => {
                return Err(format!(
                    "domain {} has unknown target_kind {other}",
                    domain.host
                ))
            }
        };
        rows.push(row);
        routed_domains.insert(domain.host.clone(), (uid, owner.username.clone(), owner.id));
    }
    let mut route_rows = Vec::new();
    for route in &routes {
        let Some((uid, username, owner_id)) = routed_domains.get(&route.domain_host) else {
            continue;
        };
        let Some(limit) = limits.get(owner_id) else {
            continue;
        };
        let path_prefix = domains::normalize_route_prefix(&route.path_prefix)
            .map_err(|error| format!("route {}: {error}", route.domain_host))?;
        match route.target_kind.as_str() {
            "static" => {
                let web_path = domains::normalize_web_path(&route.web_path)
                    .map_err(|error| format!("route {}: {error}", route.domain_host))?;
                route_rows.push(map::MapRouteRow {
                    id: route.id,
                    uid: *uid,
                    host: route.domain_host.clone(),
                    username: username.clone(),
                    path_prefix,
                    kind: "static".to_string(),
                    web_path,
                    proxy: String::new(),
                });
            }
            "app" => {
                if limit.max_apps == 0 {
                    continue;
                }
                let mut port = route.target_port;
                if let Some(app_id) = route.app_id {
                    let app = apps
                        .get(&app_id)
                        .filter(|app| app.user_id == *owner_id)
                        .ok_or_else(|| {
                            format!("route {} app {app_id} is missing", route.domain_host)
                        })?;
                    if port.is_none() {
                        port = app.port;
                    }
                }
                let Some(port) = port else {
                    return Err(format!(
                        "route {} app target has no port",
                        route.domain_host
                    ));
                };
                let subnet = names::veth_subnet(*uid);
                route_rows.push(map::MapRouteRow {
                    id: route.id,
                    uid: *uid,
                    host: route.domain_host.clone(),
                    username: username.clone(),
                    path_prefix,
                    kind: "app".to_string(),
                    web_path: String::new(),
                    proxy: format!("http://{}:{port}", subnet.user_ip),
                });
            }
            other => {
                return Err(format!(
                    "route {} has unknown target_kind {other}",
                    route.domain_host
                ))
            }
        }
    }
    let mut adminer = Vec::new();
    for owner in users.values() {
        if matches!(owner.state.as_str(), "deleted" | "deleting" | "suspended") {
            continue;
        }
        let Some(limit) = limits.get(&owner.id) else {
            continue;
        };
        if !limit.php_enabled {
            continue;
        }
        let version = if config.php_versions.contains(&owner.php) {
            owner.php.clone()
        } else {
            let mut versions: Vec<String> = domains
                .iter()
                .filter(|domain| {
                    domain.user_id == owner.id
                        && domain.target_kind == "php"
                        && config.php_versions.contains(&domain.php)
                })
                .map(|domain| domain.php.clone())
                .collect();
            versions.sort();
            versions.dedup();
            if versions.is_empty() {
                continue;
            }
            versions.remove(0)
        };
        adminer.push((owner.username.clone(), version));
    }
    let content = map::render_checked(&rows, &route_rows, &adminer, config)
        .map_err(|error| error.to_string())?;
    let current = fs::read_to_string(&config.nginx_map).unwrap_or_default();
    let mut changed = false;
    if current != content {
        map::write(&config.nginx_map, &content)
            .map_err(|error| format!("{}: {error}", config.nginx_map.display()))?;
        changed = true;
    }
    let mut rewrite_rows = Vec::new();
    for domain in &domains {
        let Some((_, username, _)) = routed_domains.get(&domain.host) else {
            continue;
        };
        if domain.target_kind != "php" {
            continue;
        }
        let web_path = domains::normalize_web_path(&domain.web_path)
            .map_err(|error| format!("domain {}: {error}", domain.host))?;
        let (policy, error_document_404) = read_domain_rewrite_policy(config, username, &web_path);
        rewrite_rows.push(rewrites::RewriteMapRow {
            host: domain.host.clone(),
            front_controller: policy.front_controller.unwrap_or_default(),
            error_document_404,
            force_https: policy.force_https && domain.tls_status == "active",
        });
    }
    let rewrites_map = config.nginx_map.with_file_name("rewrites.map");
    let rendered = rewrites::render_maps(&rewrite_rows);
    let current_rewrites = fs::read_to_string(&rewrites_map).unwrap_or_default();
    if current_rewrites != rendered {
        map::write(&rewrites_map, &rendered)
            .map_err(|error| format!("{}: {error}", rewrites_map.display()))?;
        changed = true;
    }
    Ok(changed)
}

fn open_child_path(root: &Dir, relative: &str) -> Result<Dir, String> {
    let mut components = relative.split('/').filter(|part| !part.is_empty());
    let first = components.next().ok_or("empty path")?;
    let mut current = root.child(first)?;
    for component in components {
        current = current.child(component)?;
    }
    Ok(current)
}

fn web_file_exists(web: &Dir, path: &str) -> bool {
    let relative = path.trim_start_matches('/');
    if relative.is_empty() {
        return false;
    }
    let mut parts: Vec<&str> = relative.split('/').collect();
    let Some(name) = parts.pop() else {
        return false;
    };
    let Some(first) = parts.first() else {
        return web.file_exists(name).unwrap_or(false);
    };
    let mut current = match web.child(first) {
        Ok(dir) => dir,
        Err(_) => return false,
    };
    for component in parts.iter().skip(1) {
        match current.child(component) {
            Ok(dir) => current = dir,
            Err(_) => return false,
        }
    }
    current.file_exists(name).unwrap_or(false)
}

fn read_domain_rewrite_policy(
    config: &config::Config,
    username: &str,
    web_path: &str,
) -> (rewrites::RewritePolicy, String) {
    let home_path = names::home(&config.user_root, username);
    let Ok(home) = Dir::open(&home_path) else {
        return (rewrites::RewritePolicy::default(), String::new());
    };
    let Ok(web) = open_child_path(&home, web_path) else {
        return (rewrites::RewritePolicy::default(), String::new());
    };
    let Ok(Some(bytes)) = web.read_optional(".htaccess", rewrites::MAX_HTACCESS_BYTES) else {
        return (rewrites::RewritePolicy::default(), String::new());
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return (rewrites::RewritePolicy::default(), String::new());
    };
    let policy = rewrites::parse(&text);
    let error_document_404 = policy
        .error_document_404
        .clone()
        .filter(|path| web_file_exists(&web, path))
        .unwrap_or_default();
    (policy, error_document_404)
}

fn user_effective_limits(
    store: &store::Store,
    user: &store::User,
) -> Result<packages::EffectiveLimits, String> {
    let package = match user.package_id {
        Some(id) => store.package_by_id(id).map_err(|error| error.to_string())?,
        None => None,
    };
    let overrides = store
        .user_overrides(user.id)
        .map_err(|error| error.to_string())?;
    let effective = packages::resolve(
        user.quota_mb,
        user.quota_inodes,
        &user.php,
        package.as_ref(),
        &overrides,
    );
    packages::validate_effective(&effective).map_err(|error| error.to_string())?;
    Ok(effective)
}

fn sync_slices(
    config: &config::Config,
    store: &store::Store,
    runner: &mut Runner,
) -> Result<(), String> {
    trusted_directory(&config.systemd_unit_dir, !cfg!(test))?;
    let mut desired_slice = std::collections::BTreeMap::new();
    let mut desired_unit = std::collections::BTreeMap::new();
    for user in store.users().map_err(|error| error.to_string())? {
        if user.state == "deleted" {
            continue;
        }
        let uid = u32::try_from(user.id)
            .map_err(|_| format!("user {} id {} is not a valid uid", user.username, user.id))?;
        let effective = user_effective_limits(store, &user)?;
        if let Some(content) = plan::slice_dropin(&effective) {
            desired_slice.insert(
                plan::slice_dropin_dir(uid),
                (uid, content, effective.clone()),
            );
        }
        if effective.webdav_enabled
            && !matches!(user.state.as_str(), "deleted" | "deleting" | "suspended")
        {
            let content = plan::unit_slice_dropin(uid);
            for unit in [
                names::dufs_service(&user.username),
                names::files_proxy_service(&user.username),
            ] {
                desired_unit.insert(plan::unit_dropin_dir(&unit), (unit, content.clone()));
            }
        }
    }

    let mut changed = false;
    let mut restart = std::collections::BTreeSet::new();
    let mut changed_slice_runtime: std::collections::BTreeMap<
        u32,
        Option<packages::EffectiveLimits>,
    > = std::collections::BTreeMap::new();
    for (dir, (uid, content, effective)) in &desired_slice {
        if write_resource_dropin(config, dir, content)? {
            changed = true;
            changed_slice_runtime.insert(*uid, Some(effective.clone()));
        }
    }
    for (dir, (unit, content)) in &desired_unit {
        if write_resource_dropin(config, dir, content)? {
            changed = true;
            restart.insert(unit.clone());
        }
    }

    for entry in fs::read_dir(&config.systemd_unit_dir)
        .map_err(|error| format!("{}: {error}", config.systemd_unit_dir.display()))?
    {
        let entry = entry.map_err(|error| format!("unit dir: {error}"))?;
        let name_os = entry.file_name();
        let Some(name) = name_os.to_str() else {
            continue;
        };
        let path = entry.path();
        if name.starts_with("r3panel-user-") && name.ends_with(".slice") {
            if remove_owned_file(&path)? {
                changed = true;
            }
            continue;
        }
        let stale = if is_slice_dropin_dir(name) {
            !desired_slice.contains_key(name)
        } else if is_unit_dropin_dir(name) {
            !desired_unit.contains_key(name)
        } else {
            false
        };
        if !stale {
            continue;
        }
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        if !metadata.file_type().is_dir() {
            continue;
        }
        trusted_directory(&path, !cfg!(test))?;
        let removed_conf = remove_owned_file(&path.join(plan::RESOURCE_DROPIN))?;
        let removed_tmp = remove_owned_file(&path.join(plan::RESOURCE_DROPIN_TMP))?;
        if removed_conf || removed_tmp {
            changed = true;
        }
        if removed_conf {
            if let Some(uid) = slice_dropin_uid(name) {
                changed_slice_runtime.insert(uid, None);
            }
        }
        let _ = fs::remove_dir(&path);
    }

    if !changed {
        return Ok(());
    }
    runner.exec("systemctl", &["daemon-reload".to_string()])?;
    for unit in restart {
        runner.exec_ok("systemctl", &["try-restart".into(), unit]);
    }
    for (uid, limits) in changed_slice_runtime {
        let unit = format!("user-{uid}.slice");
        let active = runner
            .output(
                "systemctl",
                &["is-active".into(), "--quiet".into(), unit.clone()],
            )
            .map(|output| output.is_some())
            .unwrap_or(false);
        if !active {
            continue;
        }
        let mut args = vec!["set-property".to_string(), "--runtime".to_string(), unit];
        args.extend(runtime_slice_properties(limits.as_ref()));
        runner.exec_ok("systemctl", &args);
    }
    Ok(())
}

fn slice_dropin_uid(name: &str) -> Option<u32> {
    name.strip_prefix("user-")?
        .strip_suffix(".slice.d")?
        .parse()
        .ok()
}

fn runtime_slice_properties(limits: Option<&packages::EffectiveLimits>) -> Vec<String> {
    let quota = limits
        .filter(|limits| limits.cpu_quota_percent > 0)
        .map(|limits| format!("CPUQuota={}%", limits.cpu_quota_percent))
        .unwrap_or_else(|| "CPUQuota=".to_string());
    let memory = limits
        .filter(|limits| limits.memory_limit_mb > 0)
        .map(|limits| format!("MemoryMax={}M", limits.memory_limit_mb))
        .unwrap_or_else(|| "MemoryMax=infinity".to_string());
    let swap = if limits.is_some_and(|limits| limits.memory_limit_mb > 0) {
        "MemorySwapMax=0".to_string()
    } else {
        "MemorySwapMax=infinity".to_string()
    };
    let io = limits
        .filter(|limits| limits.io_weight > 0)
        .map(|limits| format!("IOWeight={}", limits.io_weight))
        .unwrap_or_else(|| "IOWeight=".to_string());
    let tasks = limits
        .filter(|limits| limits.max_processes > 0)
        .map(|limits| format!("TasksMax={}", limits.max_processes))
        .unwrap_or_else(|| "TasksMax=infinity".to_string());
    vec![quota, memory, swap, io, tasks]
}

fn is_slice_dropin_dir(name: &str) -> bool {
    let Some(id) = name
        .strip_prefix("user-")
        .and_then(|rest| rest.strip_suffix(".slice.d"))
    else {
        return false;
    };
    !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_unit_dropin_dir(name: &str) -> bool {
    (name.starts_with("r3panel-dufs@") || name.starts_with("r3panel-files@"))
        && name.ends_with(".service.d")
}

fn remove_owned_file(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_dir() {
                return Err(format!("{}: expected a generated file", path.display()));
            }
            fs::remove_file(path).map_err(|error| format!("{}: {error}", path.display()))?;
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn write_resource_dropin(
    config: &config::Config,
    dir_name: &str,
    content: &str,
) -> Result<bool, String> {
    let dir = config.systemd_unit_dir.join(dir_name);
    if !dir.is_dir() {
        match fs::create_dir(&dir) {
            Ok(()) => {
                fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))
                    .map_err(|error| format!("{}: {error}", dir.display()))?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(format!("{}: {error}", dir.display())),
        }
    }
    trusted_directory(&dir, !cfg!(test))?;
    let path = dir.join(plan::RESOURCE_DROPIN);
    match fs::read_to_string(&path) {
        Ok(current) if current == content => return Ok(false),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("{}: {error}", path.display())),
    }
    let temporary = dir.join(plan::RESOURCE_DROPIN_TMP);
    fs::write(&temporary, content.as_bytes())
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(0o644))
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::rename(&temporary, &path).map_err(|error| format!("{}: {error}", path.display()))?;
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
    runner.crontab_remove(&names::unix_user(username));
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CronSpec {
    id: i64,
    schedule: String,
    command: String,
    timeout_seconds: u32,
    memory_mb: u32,
}

fn validated_user_cron(store: &store::Store, user: &store::User) -> Result<Vec<CronSpec>, String> {
    let mut specs = Vec::new();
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
        let timeout_seconds = cron::validate_timeout(job.timeout_seconds)
            .map_err(|error| format!("cron job {}: {error}", job.id))?;
        let memory_mb = cron::validate_memory(job.memory_mb)
            .map_err(|error| format!("cron job {}: {error}", job.id))?;
        specs.push(CronSpec {
            id: job.id,
            schedule,
            command,
            timeout_seconds,
            memory_mb,
        });
    }
    Ok(specs)
}

fn write_cron_include(path: &Path, content: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("{} has no parent", path.display()))?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty() && !name.contains('/'))
        .ok_or_else(|| format!("{} has no valid filename", path.display()))?;
    if fs::read_to_string(path).ok().as_deref() == Some(content) {
        return Ok(());
    }
    let temporary = parent.join(format!(".{file_name}.tmp"));
    fs::write(&temporary, content.as_bytes())
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(0o644))
        .map_err(|error| format!("{}: {error}", temporary.display()))?;
    fs::rename(&temporary, path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(())
}

fn pending_cron_requests(config: &config::Config, store: &store::Store) -> Result<bool, String> {
    let run = match Dir::open(&config.run_dir) {
        Ok(run) => run,
        Err(_) => return Ok(false),
    };
    for user in store.users().map_err(|error| error.to_string())? {
        if user.state != "running" {
            continue;
        }
        let Ok(user_dir) = run.child(&user.username) else {
            continue;
        };
        let Ok(submit) = user_dir.child("cron-submit") else {
            continue;
        };
        if submit.exists("crontab")? {
            return Ok(true);
        }
    }
    Ok(false)
}

#[allow(clippy::cognitive_complexity)]
fn process_php_reload(config: &config::Config, runner: &mut Runner) -> Result<(), String> {
    if !queue::php_reload_requested(&config.run_dir).map_err(|error| error.to_string())? {
        return Ok(());
    }
    queue::remove_php_reload_request(&config.run_dir).map_err(|error| error.to_string())?;
    let outcome = (|| -> Result<String, String> {
        for version in &config.php_versions {
            let binary = config.php_fpm_bin.replace("{version}", version);
            if !runner.is_mock() && !Path::new(&binary).is_file() {
                return Err(format!("PHP {version} FPM binary {binary} is missing"));
            }
            runner.exec(&binary, &["-t".into()])?;
        }
        let mut reloaded = 0usize;
        for version in &config.php_versions {
            let service = config.php_fpm_service.replace("{version}", version);
            let active = runner
                .output("systemctl", &["is-active".into(), service.clone()])?
                .is_some_and(|output| output.trim() == "active");
            if active || runner.is_mock() {
                runner.exec("systemctl", &["reload".into(), service])?;
                reloaded += 1;
            }
        }
        Ok(format!(
            "tested {} PHP version(s); reloaded {} active FPM service(s)",
            config.php_versions.len(),
            reloaded
        ))
    })();
    let message = match outcome {
        Ok(message) => format!("ok: {message}"),
        Err(error) => format!("error: {}", tls::short_error(&error, 300)),
    };
    let queue_path = queue::dir(&config.run_dir);
    let queue_dir = Dir::open(&queue_path)?;
    let root_owner = if cfg!(test) { None } else { Some((0, 0)) };
    let result = queue::PHP_RELOAD_RESULT;
    let temporary = ".php-reload.result.tmp";
    let _ = queue_dir.remove_file(result);
    let _ = queue_dir.write(temporary, message.as_bytes(), 0o644, root_owner);
    queue_dir.rename(temporary, result)?;
    Ok(())
}

fn normalize_file_mode(value: &str) -> Result<(String, u32), String> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.len() > 4
        || !trimmed.bytes().all(|byte| (b'0'..=b'7').contains(&byte))
    {
        return Err("mode must be one to four octal digits (for example 644)".to_string());
    }
    let parsed = u32::from_str_radix(trimmed, 8).map_err(|_| "invalid octal mode".to_string())?;
    if parsed > 0o777 {
        return Err("mode may not set special bits (maximum 0777)".to_string());
    }
    Ok((format!("{parsed:03o}"), parsed))
}

fn open_home_parent(home_path: &Path, relative: &str) -> Result<(Dir, String, PathBuf), String> {
    files::validate_relative(relative).map_err(|error| format!("path: {error}"))?;
    let parts: Vec<&str> = relative.split('/').collect();
    let (name, parents) = parts
        .split_last()
        .ok_or_else(|| "path is empty".to_string())?;
    let mut parent = Dir::open(home_path)?;
    let mut absolute = home_path.to_path_buf();
    for component in parents {
        parent = parent.child(component)?;
        absolute.push(component);
    }
    Ok((parent, (*name).to_string(), absolute))
}

fn tenant_command_output(
    program: &str,
    args: &[String],
    uid: u32,
    gid: u32,
) -> Result<Vec<u8>, String> {
    let mut command = Command::new(program);
    command.args(args).uid(uid).gid(gid).stdin(Stdio::null());
    let output = command
        .output()
        .map_err(|error| format!("{program}: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "{program} failed ({}): {}",
            output.status,
            tls::short_error(&stderr, 300)
        ));
    }
    Ok(output.stdout)
}

/// Process atomic file-operation requests written by the panel into the
/// private queue spool. Every operation is revalidated here and runs either
/// through anchored no-follow file descriptors (chmod) or as the tenant uid
/// (tar/unzip), never as root on tenant-controlled paths.
#[allow(clippy::cognitive_complexity)]
fn process_file_operations(config: &config::Config, store: &store::Store) -> Result<(), String> {
    let queue_path = queue::dir(&config.run_dir);
    if !queue_path.is_dir() {
        return Ok(());
    }
    let queue_dir = Dir::open(&queue_path)?;
    let requests = queue::file_operation_requests(&config.run_dir)
        .map_err(|error| format!("file operation queue: {error}"))?;
    for id in requests {
        let request_name = format!("{id}.fop");
        let bytes = match queue_dir.read_optional(&request_name, 4096) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => continue,
            Err(error) => {
                let _ = write_file_operation_result(&queue_dir, &id, false, &error);
                let _ = queue_dir.remove_file(&request_name);
                continue;
            }
        };
        let outcome = (|| -> Result<String, String> {
            let text = std::str::from_utf8(&bytes)
                .map_err(|_| "request is not valid UTF-8".to_string())?;
            let value: Value =
                serde_json::from_str(text).map_err(|_| "request is not valid JSON".to_string())?;
            let object = value
                .as_object()
                .ok_or_else(|| "request must be a JSON object".to_string())?;
            if object.get("id").and_then(Value::as_str) != Some(id.as_str()) {
                return Err("request id mismatch".to_string());
            }
            execute_file_operation(config, store, object)
        })();
        match outcome {
            Ok(message) => {
                write_file_operation_result(&queue_dir, &id, true, &message)?;
            }
            Err(error) => {
                write_file_operation_result(&queue_dir, &id, false, &error)?;
            }
        }
        queue_dir.remove_file(&request_name)?;
    }
    Ok(())
}

fn write_file_operation_result(
    queue_dir: &Dir,
    id: &str,
    ok: bool,
    message: &str,
) -> Result<(), String> {
    let bounded = tls::short_error(message, 300);
    let result = json!({"id": id, "ok": ok, "message": bounded}).to_string();
    let result_name = format!("{id}.fres");
    let temporary = format!(".{id}.fres.tmp");
    let root_owner = if cfg!(test) { None } else { Some((0, 0)) };
    let _ = queue_dir.remove_file(&temporary);
    queue_dir.write(&temporary, result.as_bytes(), 0o644, root_owner)?;
    queue_dir.rename(&temporary, &result_name)
}

#[allow(clippy::cognitive_complexity)]
fn execute_file_operation(
    config: &config::Config,
    store: &store::Store,
    request: &serde_json::Map<String, Value>,
) -> Result<String, String> {
    let user_id = request
        .get("user_id")
        .and_then(Value::as_i64)
        .ok_or_else(|| "missing user_id".to_string())?;
    let user = store
        .user(user_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "user does not exist".to_string())?;
    if matches!(user.state.as_str(), "deleted" | "deleting" | "suspended") {
        return Err("file operations are not available for this account state".to_string());
    }
    let limits = user_effective_limits(store, &user)?;
    if !limits.webdav_enabled {
        return Err("WebDAV/Files is disabled for this account".to_string());
    }
    let kind = request
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing kind".to_string())?;
    let path = request
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing path".to_string())?;
    if path.is_empty() || path.len() > 1024 {
        return Err("path must be 1-1024 bytes relative to the account home".to_string());
    }
    let uid = u32::try_from(user.id).map_err(|_| "invalid user id".to_string())?;
    let home_path = names::home(&config.user_root, &user.username);
    let (parent, name, parent_absolute) = open_home_parent(&home_path, path)?;
    if name.is_empty() || name == "." || name == ".." {
        return Err("invalid target name".to_string());
    }
    match kind {
        "chmod" => {
            let mode = request
                .get("mode")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing mode".to_string())?;
            let (canonical, mode_value) = normalize_file_mode(mode)?;
            parent.chmod_owned(&name, mode_value, uid)?;
            Ok(format!("mode {canonical}"))
        }
        "compress" => {
            parent.stat_owned(&name, uid)?;
            let archive_name = format!("{name}.tar.gz");
            if archive_name.len() > 240 {
                return Err("archive name is too long".to_string());
            }
            if parent.exists(&archive_name)? {
                return Err(format!("archive already exists: {archive_name}"));
            }
            let request_id = request
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing id".to_string())?;
            let temporary = format!(".r3panel-{request_id}.tar.gz");
            if parent.exists(&temporary)? {
                parent.remove_file(&temporary)?;
            }
            let archive_absolute = parent_absolute.join(&temporary);
            let args = vec![
                "-czf".to_string(),
                archive_absolute.display().to_string(),
                "-C".to_string(),
                parent_absolute.display().to_string(),
                name.clone(),
            ];
            let result = (|| -> Result<(), String> {
                run_tenant_command("tar", &args, uid, uid, None, None)?;
                if parent.stat_owned(&temporary, uid)? {
                    return Err("compression produced an unexpected directory".to_string());
                }
                if parent.exists(&archive_name)? {
                    return Err(format!("archive already exists: {archive_name}"));
                }
                parent.rename(&temporary, &archive_name)?;
                Ok(())
            })();
            if let Err(error) = result {
                let _ = parent.remove_file(&temporary);
                return Err(error);
            }
            Ok(format!("created {archive_name}"))
        }
        "extract" => {
            if parent.stat_owned(&name, uid)? {
                return Err("only archive files can be extracted".to_string());
            }
            let lower = name.to_ascii_lowercase();
            let (base, format) = if lower.ends_with(".tar.gz") {
                (&name[..name.len() - 7], "tar.gz")
            } else if lower.ends_with(".tgz") {
                (&name[..name.len() - 4], "tgz")
            } else if lower.ends_with(".zip") {
                (&name[..name.len() - 4], "zip")
            } else {
                return Err("extract supports .tar.gz, .tgz and .zip archives".to_string());
            };
            if base.is_empty() || base == "." || base == ".." || base.len() > 200 {
                return Err("archive name does not yield a valid directory name".to_string());
            }
            if parent.exists(base)? {
                return Err(format!("destination already exists: {base}"));
            }
            let archive_absolute = parent_absolute.join(&name);
            let destination_absolute = parent_absolute.join(base);
            let _destination = parent.ensure_child(base, 0o755, Some((uid, uid)))?;
            let result = (|| -> Result<(), String> {
                if format == "zip" {
                    let list = tenant_command_output(
                        "unzip",
                        &["-Z1".to_string(), archive_absolute.display().to_string()],
                        uid,
                        uid,
                    )?;
                    for line in String::from_utf8_lossy(&list).lines() {
                        let entry = line.trim_end_matches('\r');
                        if entry.is_empty() {
                            continue;
                        }
                        let trimmed = entry.trim_end_matches('/');
                        if trimmed.is_empty()
                            || trimmed.starts_with('/')
                            || trimmed
                                .split('/')
                                .any(|part| part.is_empty() || part == "." || part == "..")
                            || entry.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
                        {
                            return Err("archive contains an unsafe member path".to_string());
                        }
                    }
                    run_tenant_command(
                        "unzip",
                        &[
                            "-q".to_string(),
                            archive_absolute.display().to_string(),
                            "-d".to_string(),
                            destination_absolute.display().to_string(),
                        ],
                        uid,
                        uid,
                        None,
                        None,
                    )?;
                } else {
                    let list = tenant_command_output(
                        "tar",
                        &["-tzvf".to_string(), archive_absolute.display().to_string()],
                        uid,
                        uid,
                    )?;
                    for line in String::from_utf8_lossy(&list).lines() {
                        match line.as_bytes().first() {
                            None => continue,
                            Some(b'-') | Some(b'd') => {}
                            _ => {
                                return Err(
                                    "archive contains symlinks or special members".to_string()
                                )
                            }
                        }
                    }
                    run_tenant_command(
                        "tar",
                        &[
                            "-xzf".to_string(),
                            archive_absolute.display().to_string(),
                            "-C".to_string(),
                            destination_absolute.display().to_string(),
                            "--no-same-owner".to_string(),
                            "--no-same-permissions".to_string(),
                            "--no-overwrite-dir".to_string(),
                        ],
                        uid,
                        uid,
                        None,
                        None,
                    )?;
                }
                Ok(())
            })();
            if let Err(error) = result {
                let _ = parent.remove_tree(base);
                return Err(error);
            }
            Ok(format!("extracted to {base}"))
        }
        _ => Err("unsupported file operation kind".to_string()),
    }
}

fn parse_crontab_text(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut jobs = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line
            .bytes()
            .any(|byte| (byte < 0x20 && byte != b'\t') || byte == 0x7f)
        {
            return Err("crontab line contains control characters".to_string());
        }
        if line.starts_with('@') {
            return Err("special @cron entries are not supported".to_string());
        }
        if let Some((name, _)) = line.split_once('=') {
            if name
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                continue;
            }
        }
        let mut rest = line;
        let mut fields = Vec::with_capacity(5);
        for _ in 0..5 {
            let Some(index) = rest.find(|ch: char| ch.is_whitespace()) else {
                return Err("crontab line needs five schedule fields and a command".to_string());
            };
            fields.push(&rest[..index]);
            rest = rest[index..].trim_start();
        }
        let command = rest.trim();
        if command.is_empty() {
            return Err("crontab line needs a command".to_string());
        }
        let schedule = field_join(&fields);
        let schedule = cron::validate_schedule(&schedule).map_err(|error| error.to_string())?;
        let command = cron::validate_command(command).map_err(|error| error.to_string())?;
        jobs.push((schedule, command));
        if jobs.len() > 256 {
            return Err("crontab has too many entries".to_string());
        }
    }
    Ok(jobs)
}

fn field_join(fields: &[&str]) -> String {
    fields.join(" ")
}

fn write_cron_result(config: &config::Config, username: &str, result: &str) -> Result<(), String> {
    let run = Dir::open(&config.run_dir)?;
    let user_dir = run.child(username)?;
    let root_owner = if cfg!(test) { None } else { Some((0, 0)) };
    let cron_dir = user_dir.ensure_child("cron", 0o711, root_owner)?;
    let bounded: String = result.chars().take(512).collect();
    cron_dir.write("result", bounded.as_bytes(), 0o644, root_owner)
}

#[allow(clippy::cognitive_complexity)]
fn sync_cron_requests(config: &config::Config, store: &mut store::Store) -> Result<(), String> {
    let now = now();
    let users = store.users().map_err(|error| error.to_string())?;
    for user in users {
        if user.state != "running" {
            continue;
        }
        let uid = u32::try_from(user.id).map_err(|_| "invalid user id".to_string())?;
        let run = Dir::open(&config.run_dir)?;
        let Ok(user_dir) = run.child(&user.username) else {
            continue;
        };
        let Ok(submit) = user_dir.child("cron-submit") else {
            continue;
        };
        let read = if cfg!(test) {
            submit.read_optional("crontab", 65_536)
        } else {
            submit.read_optional_owned("crontab", 65_536, uid)
        };
        let bytes = match read {
            Ok(Some(bytes)) => bytes,
            Ok(None) => continue,
            Err(error) => {
                let _ = write_cron_result(config, &user.username, &format!("error: {error}"));
                let _ = submit.remove_file("crontab");
                continue;
            }
        };
        let result = (|| -> Result<usize, String> {
            let text = std::str::from_utf8(&bytes)
                .map_err(|_| "crontab is not valid UTF-8".to_string())?;
            let jobs = parse_crontab_text(text)?;
            let limits = user_effective_limits(store, &user)?;
            if !limits.cron_enabled {
                return Err("cron is disabled for this account".to_string());
            }
            if limits.max_cron_jobs > 0 && jobs.len() > limits.max_cron_jobs as usize {
                return Err(format!(
                    "too many cron jobs (limit {})",
                    limits.max_cron_jobs
                ));
            }
            let stored = store
                .replace_cron_jobs(user.id, &jobs, now)
                .map_err(|error| error.to_string())?;
            let _ = store.audit(
                None,
                Some(user.id),
                "cron.wrapper.sync",
                &format!("jobs={}", stored.len()),
                now,
            );
            Ok(stored.len())
        })();
        let message = match result {
            Ok(count) => format!("ok {count}"),
            Err(error) => {
                eprintln!("cron wrapper {}: {error}", user.username);
                format!("error: {error}")
            }
        };
        // Remove old result before publishing the new one, then remove the
        // request last so the wrapper cannot observe a partial update.
        let _ = write_cron_result(config, &user.username, "");
        write_cron_result(config, &user.username, &message)?;
        submit.remove_file("crontab")?;
    }
    Ok(())
}

fn sync_cron_schedule(
    config: &config::Config,
    store: &store::Store,
    runner: &mut Runner,
) -> Result<(), String> {
    let include = &config.cron_include;
    let parent = include
        .parent()
        .ok_or_else(|| format!("{} has no parent", include.display()))?;
    let parent_meta =
        fs::symlink_metadata(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    if !parent_meta.file_type().is_dir() || parent_meta.file_type().is_symlink() {
        return Err(format!("{} must be a directory", parent.display()));
    }
    trusted_directory(parent, !cfg!(test))?;
    let existed = match fs::symlink_metadata(include) {
        Ok(meta) if meta.file_type().is_file() => true,
        Ok(_) => {
            return Err(format!(
                "{} must be a regular file, not a symlink or directory",
                include.display()
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(format!("{}: {error}", include.display())),
    };

    let root_owner = if runner.is_mock() { None } else { Some((0, 0)) };
    let mut jobs = Vec::new();
    for user in store.users().map_err(|error| error.to_string())? {
        if user.state != "running" {
            continue;
        }
        let effective = user_effective_limits(store, &user)?;
        let uid = u32::try_from(user.id)
            .map_err(|_| format!("user {} id {} is not a valid uid", user.username, user.id))?;
        let run = Dir::open(&config.run_dir)?;
        if !effective.cron_enabled {
            if let Ok(dir) = run.child(&user.username) {
                if let Ok(cron_dir) = dir.child("cron") {
                    for name in cron_dir.entry_names()? {
                        if name != "current" && name != "result" {
                            cron_dir.remove_file(&name)?;
                        }
                    }
                    cron_dir.write("current", b"", 0o644, root_owner)?;
                }
            }
            continue;
        }
        let specs = validated_user_cron(store, &user)?;
        let dir = match run.child(&user.username) {
            Ok(dir) => dir,
            Err(_) if specs.is_empty() => continue,
            Err(error) => return Err(error),
        };
        let submit_owner = if runner.is_mock() {
            None
        } else {
            Some((uid, uid))
        };
        let _ = dir.ensure_child("cron-submit", 0o700, submit_owner);
        let existing_cron = dir.child("cron").ok();
        if specs.is_empty() && existing_cron.is_none() {
            continue;
        }
        let home_path = names::home(&config.user_root, &user.username);
        let own_owner = if runner.is_mock() {
            None
        } else {
            Some((uid, uid))
        };
        if !specs.is_empty() {
            let home = Dir::open(&home_path)?;
            let logs = home.ensure_child("logs", 0o700, own_owner)?;
            let _ = logs.ensure_child("cron", 0o700, own_owner)?;
        }
        let cron_dir = match existing_cron {
            Some(cron_dir) => cron_dir,
            None => dir.ensure_child("cron", 0o711, root_owner)?,
        };
        let mut current_text = String::new();
        for spec in &specs {
            current_text.push_str(&format!("{} {}\n", spec.schedule, spec.command));
        }
        cron_dir.write("current", current_text.as_bytes(), 0o644, root_owner)?;
        let mut desired = std::collections::BTreeSet::new();
        for spec in specs {
            let log_path = home_path
                .join("logs/cron")
                .join(format!("{}.log", spec.id))
                .display()
                .to_string();
            let script = cron::render_job_script(
                spec.id,
                &spec.command,
                &log_path,
                &config.cron_timeout_bin,
                spec.timeout_seconds,
                spec.memory_mb,
            );
            let name = spec.id.to_string();
            desired.insert(name.clone());
            if cron_dir.read_optional(&name, 16 * 1024)?.as_deref() != Some(script.as_bytes()) {
                let temporary = format!("{name}.tmp");
                cron_dir.write(&temporary, script.as_bytes(), 0o644, root_owner)?;
                cron_dir.rename(&temporary, &name)?;
            }
            jobs.push(cron::ScheduledJob {
                schedule: spec.schedule,
                uid,
                job_id: spec.id,
                username: user.username.clone(),
                home: home_path.display().to_string(),
                wrapper: names::run_dir(&config.run_dir, &user.username)
                    .join("cron")
                    .join(&name)
                    .display()
                    .to_string(),
            });
        }
        for name in cron_dir.entry_names()? {
            if name != "current" && name != "result" && !desired.contains(&name) {
                cron_dir.remove_file(&name)?;
            }
        }
    }

    let content = cron::render_schedule_file(&jobs, &config.systemd_run_bin);
    write_cron_include(include, &content)?;
    if !existed {
        // Migration from v0.6.0 and earlier: clear per-user crontabs now that
        // the root-owned dispatcher include owns scheduling.
        for user in store.users().map_err(|error| error.to_string())? {
            if user.state != "deleted" {
                runner.crontab_remove(&names::unix_user(&user.username));
            }
        }
    }
    Ok(())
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
    _store: &store::Store,
    runner: &mut Runner,
) -> Result<bool, String> {
    let content = plan::sshd_config(config)?;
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

fn disable_files_units(runner: &mut Runner, username: &str) {
    disable_files(runner, username);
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
    cleanup_netns(runner, user)?;
    let mut effective = user_effective_limits(store, user)?;
    effective.max_apps = 0;
    sync_apps(config, store, runner, user, &effective, false)?;
    remove_isolated_php(config, runner, user, true)?;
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
        cleanup_netns(runner, &user)?;
        remove_isolated_php(config, runner, &user, true)?;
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
