//! Hosting user administration.
//!
//! Hosting-user administration, modeled on Linux account tools.
//!
//! Passwords are never accepted in argv. On a terminal `user add`/`user
//! password` prompt twice with echo disabled like `adduser`/`passwd`; when
//! stdin is not a terminal (scripts), one password line is read from stdin.

use std::error::Error;
use std::io::{self, IsTerminal, Write};
use std::path::Path;

use r3panel::packages::UserOverrides;
use r3panel::{auth, config, control, hosting, present, store, system};
use rustix::termios::{tcgetattr, tcsetattr, LocalModes, OptionalActions};
use serde_json::json;

const USAGE: &str = "usage: user add <username> [--role root|user] [--php V] [--quota-mb N] [--quota-inodes N] [--bandwidth-mb N] [--max-domains N] [--max-databases N] [--max-ssh-keys N] [--max-cron-jobs N] [--package NAME] [--display-name LABEL] [--email ADDRESS] [--allow-weak-password] | \
user password <username> | user list | user disable <username> | user enable <username> | \
user start <username|id> | user stop <username|id> | user suspend <username|id> [--reason TEXT] | user resume <username|id> | user delete <username|id> --yes | user totp-status <username|id> | \
user rename <username|id> <new-username> --confirm | user rename-status <username|id> | \
user display-name <username> <label> | user email <username> <address> | user role <username> <root|user> | user bandwidth <username|id> | user usage <username|id> | \
user package <username|id> <package|none> | user overrides <username|id> | \
user override <username|id> [--quota-mb N] [--quota-inodes N] [--bandwidth-mb N] [--cpu-quota-percent N] [--memory-limit-mb N] [--io-weight N] [--max-processes N] [--bandwidth-rate-kbps N] [--max-domains N] [--max-databases N] [--max-ssh-keys N] [--max-cron-jobs N] [--max-apps N] [--sftp-enabled BOOL] [--webdav-enabled BOOL] [--ssh-shell-enabled BOOL] [--php-enabled BOOL] [--php-mode shared|isolated] [--cron-enabled BOOL] [--php V] [--clear] | \
user override <username|id> --clear-<field> | user help";

fn only_json_tail(args: &[String], used: usize, usage: &str) -> Result<(), Box<dyn Error>> {
    for argument in args.iter().skip(used) {
        if argument != "--json" {
            return Err(format!("unexpected argument `{argument}`; {usage}").into());
        }
    }
    Ok(())
}

pub fn run(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help" | "-h") {
        println!("{USAGE}");
        return Ok(());
    }
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    match args.first().map(String::as_str) {
        Some("add") => add(&config, &mut store, args),
        Some("password") => password(&config, &mut store, args),
        Some("list") => list(&store, args),
        Some("disable") => disabled(&mut store, args, true),
        Some("enable") => disabled(&mut store, args, false),
        Some("start") => transition(&config, &mut store, args, control::UserAction::Start),
        Some("stop") => transition(&config, &mut store, args, control::UserAction::Stop),
        Some("suspend") => suspend(&config, &mut store, args),
        Some("resume") => resume(&config, &mut store, args),
        Some("totp-status") => totp_status(&store, args),
        Some("delete") => {
            if !args.iter().any(|arg| arg == "--yes") {
                return Err("user delete requires --yes".into());
            }
            transition(&config, &mut store, args, control::UserAction::Delete)
        }
        Some("rename") => rename(&config, &mut store, args),
        Some("rename-status") => rename_status(&store, args),
        Some("display-name") => display_name(&mut store, args),
        Some("email") => email(&mut store, args),
        Some("role") => role(&mut store, args),
        Some("bandwidth") => bandwidth(&store, args),
        Some("usage") => usage(&store, args),
        Some("package") => user_package(&config, &mut store, args),
        Some("overrides") => user_overrides(&store, args),
        Some("override") => user_override(&config, &mut store, args),
        _ => Err(USAGE.into()),
    }
}

fn add(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let username = hosting::validate_username(required(args, 1, "username")?)?;
    let mut role = "user".to_string();
    let mut allow_weak_password = false;
    let mut display_name = String::new();
    let mut email = String::new();
    let mut package_name: Option<String> = None;
    let mut explicit_quota: Option<u64> = None;
    let mut explicit_php: Option<String> = None;
    let mut quota_inodes: Option<u64> = None;
    let mut bandwidth_mb: Option<u64> = None;
    let mut max_domains: Option<u32> = None;
    let mut max_databases: Option<u32> = None;
    let mut max_ssh_keys: Option<u32> = None;
    let mut max_cron_jobs: Option<u32> = None;
    let default_php = config
        .php_versions
        .first()
        .cloned()
        .ok_or("no PHP versions are configured")?;
    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--role" => {
                role = required(args, index + 1, "--role value")?.to_string();
                index += 2;
            }
            "--php" => {
                explicit_php = Some(required(args, index + 1, "--php value")?.to_string());
                index += 2;
            }
            "--quota-mb" => {
                explicit_quota = Some(required(args, index + 1, "--quota-mb value")?.parse()?);
                index += 2;
            }
            "--quota-inodes" => {
                quota_inodes = Some(required(args, index + 1, "--quota-inodes value")?.parse()?);
                index += 2;
            }
            "--bandwidth-mb" => {
                bandwidth_mb = Some(required(args, index + 1, "--bandwidth-mb value")?.parse()?);
                index += 2;
            }
            "--max-domains" => {
                max_domains = Some(required(args, index + 1, "--max-domains value")?.parse()?);
                index += 2;
            }
            "--max-databases" => {
                max_databases = Some(required(args, index + 1, "--max-databases value")?.parse()?);
                index += 2;
            }
            "--max-ssh-keys" => {
                max_ssh_keys = Some(required(args, index + 1, "--max-ssh-keys value")?.parse()?);
                index += 2;
            }
            "--max-cron-jobs" => {
                max_cron_jobs = Some(required(args, index + 1, "--max-cron-jobs value")?.parse()?);
                index += 2;
            }
            "--package" => {
                package_name = Some(required(args, index + 1, "--package value")?.to_string());
                index += 2;
            }
            "--display-name" | "--comment" => {
                display_name = required(args, index + 1, "--display-name value")?.to_string();
                index += 2;
            }
            "--email" => {
                email = required(args, index + 1, "--email value")?.to_string();
                index += 2;
            }
            "--allow-weak-password" => {
                allow_weak_password = true;
                index += 1;
            }
            "--json" => index += 1,
            other => return Err(format!("unknown option `{other}`").into()),
        }
    }
    auth::validate_role(&role)?;
    hosting::validate_display_name(&display_name)?;
    let email = hosting::validate_email(&email)?;
    let package_id = match &package_name {
        Some(name) => Some(super::resolve_package(store, name)?),
        None => None,
    };
    let package = match package_id {
        Some(id) => store.package_by_id(id)?,
        None => None,
    };
    let php = match (&explicit_php, &package) {
        (Some(php), _) => php.clone(),
        (None, Some(package)) => package.default_php.clone(),
        (None, None) => default_php,
    };
    hosting::validate_php(&php)?;
    let mut overrides = UserOverrides {
        quota_inodes,
        bandwidth_mb,
        max_domains,
        max_databases,
        max_ssh_keys,
        max_cron_jobs,
        ..UserOverrides::default()
    };
    if package_id.is_some() {
        if let Some(php) = explicit_php {
            overrides.php = Some(php);
        }
        if let Some(quota) = explicit_quota {
            overrides.quota_mb = Some(quota);
        }
    }
    let quota_mb = if package_id.is_some() {
        0
    } else {
        explicit_quota.unwrap_or(0)
    };
    let password = read_password(allow_weak_password)?;
    let hash = auth::hash_password(&password)?;
    let user = control::create_user(
        store,
        config,
        &store::NewUser {
            username,
            display_name,
            email,
            role,
            php,
            quota_mb,
        },
        &hash,
        &password,
        allow_weak_password,
        package_id,
        &overrides,
        None,
        super::now()?,
    )?;
    output(
        args,
        present::user(&user),
        &format!(
            "user {} id={} role={} state={} root={}",
            user.username, user.id, user.role, user.state, user.root
        ),
    )
}

fn password(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let username = auth::validate_username(required(args, 1, "username")?)?;
    only_json_tail(args, 2, "usage: user password <username> [--json]")?;
    let user = store
        .user_by_login(&username)?
        .ok_or_else(|| format!("user {username} does not exist"))?;
    let password = read_password(false)?;
    control::set_user_password(store, config, user.id, &password, None, super::now()?)?;
    output(
        args,
        json!({ "username": username, "updated": true }),
        &format!("password updated for {username}"),
    )
}

fn list(store: &store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    only_json_tail(args, 1, "usage: user list [--json]")?;
    let users = store.users()?;
    if super::json_flag(args) {
        super::print_json(json!(users.iter().map(present::user).collect::<Vec<_>>()));
    } else {
        println!(
            "{:>6} {:<16} {:<6} {:<9} quota",
            "id", "username", "role", "state"
        );
        for user in users {
            println!(
                "{:>6} {:<16} {:<6} {:<9} {} MiB",
                user.id, user.username, user.role, user.state, user.quota_mb
            );
        }
    }
    Ok(())
}

fn disabled(
    store: &mut store::Store,
    args: &[String],
    disabled: bool,
) -> Result<(), Box<dyn Error>> {
    let username = auth::validate_username(required(args, 1, "username")?)?;
    only_json_tail(args, 2, "usage: user disable|enable <username> [--json]")?;
    control::set_user_disabled(store, &username, disabled, None, super::now()?)?;
    output(
        args,
        json!({ "username": username, "disabled": disabled }),
        &format!("user {username} disabled={disabled}"),
    )
}

fn transition(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
    action: control::UserAction,
) -> Result<(), Box<dyn Error>> {
    let id = super::resolve_user(
        store,
        args.get(1).ok_or("user action needs a username or id")?,
    )?;
    let delete = matches!(action, control::UserAction::Delete);
    let usage = if delete {
        "usage: user delete <username|id> --yes [--json]"
    } else {
        "usage: user start|stop <username|id> [--json]"
    };
    let mut confirmed = false;
    for argument in args.iter().skip(2) {
        match argument.as_str() {
            "--json" => {}
            "--yes" if delete && !confirmed => confirmed = true,
            other => {
                return Err(format!("unexpected argument `{other}`; {usage}").into());
            }
        }
    }
    if delete && !confirmed {
        return Err("user delete requires --yes".into());
    }
    let user = control::user_action(store, config, id, action, None, super::now()?)?;
    if super::json_flag(args) {
        super::print_json(json!({ "id": user.id, "state": user.state }));
    } else {
        println!("user {} state={}", user.id, user.state);
    }
    Ok(())
}

fn suspend(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let id = super::resolve_user(
        store,
        args.get(1).ok_or("user suspend needs a username or id")?,
    )?;
    let mut reason = String::new();
    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => index += 1,
            "--reason" => {
                reason = required(args, index + 1, "--reason value")?.to_string();
                index += 2;
            }
            other => {
                return Err(format!(
                    "unexpected argument `{other}`; usage: user suspend <username|id> [--reason TEXT] [--json]"
                )
                .into())
            }
        }
    }
    let user = control::suspend_user(store, config, id, &reason, None, super::now()?)?;
    output(
        args,
        present::user(&user),
        &format!("user {} state={}", user.id, user.state),
    )
}

fn resume(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let id = super::resolve_user(
        store,
        args.get(1).ok_or("user resume needs a username or id")?,
    )?;
    only_json_tail(args, 2, "usage: user resume <username|id> [--json]")?;
    let user = control::resume_user(store, config, id, None, super::now()?)?;
    output(
        args,
        present::user(&user),
        &format!("user {} state={}", user.id, user.state),
    )
}

fn totp_status(store: &store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let id = super::resolve_user(
        store,
        args.get(1)
            .ok_or("user totp-status needs a username or id")?,
    )?;
    only_json_tail(args, 2, "usage: user totp-status <username|id> [--json]")?;
    let status = control::totp_status(store, id)?;
    if super::json_flag(args) {
        super::print_json(present::totp_status(&status));
    } else {
        println!(
            "user {id} totp_enabled={} pending={} recovery_codes_remaining={}",
            status.enabled, status.pending, status.recovery_codes_remaining
        );
    }
    Ok(())
}

fn rename(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let id = super::resolve_user(
        store,
        args.get(1).ok_or("user rename needs a username or id")?,
    )?;
    let new_username = required(args, 2, "new username")?;
    let mut confirmed = false;
    for argument in args.iter().skip(3) {
        match argument.as_str() {
            "--json" => {}
            "--confirm" if !confirmed => confirmed = true,
            other => {
                return Err(format!(
                    "unexpected argument `{other}`; usage: user rename <username|id> <new-username> --confirm [--json]"
                )
                .into());
            }
        }
    }
    if !confirmed {
        return Err("user rename requires --confirm".into());
    }
    let job = control::request_rename(store, config, id, new_username, None, super::now()?)?;
    if super::json_flag(args) {
        super::print_json(present::rename_job(&job));
    } else {
        println!(
            "rename job {} user={} {} -> {} status={}",
            job.id, job.user_id, job.old_username, job.new_username, job.status
        );
    }
    Ok(())
}

fn rename_status(store: &store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let id = super::resolve_user(
        store,
        args.get(1)
            .ok_or("user rename-status needs a username or id")?,
    )?;
    only_json_tail(args, 2, "usage: user rename-status <username|id> [--json]")?;
    let job = store
        .latest_rename_job(id)?
        .ok_or_else(|| format!("user {id} has no rename job"))?;
    if super::json_flag(args) {
        super::print_json(present::rename_job(&job));
    } else {
        println!(
            "rename job {} user={} {} -> {} status={} stage={} error={}",
            job.id,
            job.user_id,
            job.old_username,
            job.new_username,
            job.status,
            job.stage,
            job.error
        );
    }
    Ok(())
}

fn display_name(store: &mut store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let username = auth::validate_username(required(args, 1, "username")?)?;
    let display_name = required(args, 2, "display name")?;
    only_json_tail(
        args,
        3,
        "usage: user display-name <username> <label> [--json]",
    )?;
    let user = control::update_display_name(store, &username, display_name, None, super::now()?)?;
    if super::json_flag(args) {
        super::print_json(present::user(&user));
    } else {
        println!("user {} display_name={}", user.username, user.display_name);
    }
    Ok(())
}

fn email(store: &mut store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let username = auth::validate_username(required(args, 1, "username")?)?;
    let email = required(args, 2, "email address")?;
    only_json_tail(args, 3, "usage: user email <username> <address> [--json]")?;
    let user = control::update_email(store, &username, email, None, super::now()?)?;
    output(
        args,
        present::user(&user),
        &format!("user {} email={}", user.username, user.email),
    )
}

fn role(store: &mut store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let username = auth::validate_username(required(args, 1, "username")?)?;
    let role = required(args, 2, "role")?;
    only_json_tail(args, 3, "usage: user role <username> <root|user> [--json]")?;
    let user = control::set_user_role(store, &username, role, None, super::now()?)?;
    output(
        args,
        present::user(&user),
        &format!("user {} role={}", user.username, user.role),
    )
}

fn bandwidth(store: &store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let id = super::resolve_user(store, required(args, 1, "user")?)?;
    only_json_tail(args, 2, "usage: user bandwidth <username|id> [--json]")?;
    let view = system::user_bandwidth(store, id, super::now()?)?;
    if super::json_flag(args) {
        super::print_json(present::bandwidth(&view));
    } else {
        let percent = view
            .percent
            .map(|value| format!("{value}%"))
            .unwrap_or_else(|| "unlimited".to_string());
        println!(
            "user {id} period {} used_bytes={} used_mib={:.2} limit_mb={} percent={} limited={} warned={}",
            view.period,
            view.used_bytes,
            view.used_bytes as f64 / (1024.0 * 1024.0),
            view.limit_mb,
            percent,
            view.limited,
            view.warned
        );
    }
    Ok(())
}

fn usage(store: &store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let id = super::resolve_user(store, required(args, 1, "user")?)?;
    only_json_tail(args, 2, "usage: user usage <username|id> [--json]")?;
    let view = system::user_usage(store, id)?;
    if super::json_flag(args) {
        super::print_json(present::user_usage(&view));
    } else {
        let percent = view
            .percent
            .map(|value| format!("{value}%"))
            .unwrap_or_else(|| "unlimited".to_string());
        println!(
            "user {id} disk_bytes={} database_bytes={} total_bytes={} quota_mb={} percent={} over_quota={} database_over_quota={} cpu_usage_usec={} memory_bytes={} tasks={} io_read_bytes={} io_write_bytes={} app_log_bytes={} cron_log_bytes={} updated_at={}",
            view.disk_bytes,
            view.database_bytes,
            view.total_bytes,
            view.quota_mb,
            percent,
            view.over_quota,
            view.database_over_quota,
            view.cpu_usage_usec,
            view.memory_bytes,
            view.tasks,
            view.io_read_bytes,
            view.io_write_bytes,
            view.app_log_bytes,
            view.cron_log_bytes,
            view.updated_at
        );
    }
    Ok(())
}

fn parse_bool(value: &str) -> Result<bool, Box<dyn Error>> {
    match value {
        "true" | "yes" | "1" => Ok(true),
        "false" | "no" | "0" => Ok(false),
        _ => Err(format!("`{value}` must be true or false").into()),
    }
}

fn output_limits(args: &[String], view: &control::UserLimitView) -> Result<(), Box<dyn Error>> {
    if super::json_flag(args) {
        super::print_json(present::user_limits(view));
    } else {
        let package = view
            .package
            .as_ref()
            .map(|package| package.name.as_str())
            .unwrap_or("none");
        println!("package {package}");
        println!(
            "effective quota_mb={} quota_inodes={} bandwidth_mb={} cpu_quota_percent={} memory_limit_mb={} io_weight={} max_processes={} bandwidth_rate_kbps={} max_domains={} max_databases={} max_ssh_keys={} max_cron_jobs={} max_apps={} sftp_enabled={} webdav_enabled={} ssh_shell_enabled={} php_enabled={} php_mode={} cron_enabled={} php={}",
            view.effective.quota_mb,
            view.effective.quota_inodes,
            view.effective.bandwidth_mb,
            view.effective.cpu_quota_percent,
            view.effective.memory_limit_mb,
            view.effective.io_weight,
            view.effective.max_processes,
            view.effective.bandwidth_rate_kbps,
            view.effective.max_domains,
            view.effective.max_databases,
            view.effective.max_ssh_keys,
            view.effective.max_cron_jobs,
            view.effective.max_apps,
            view.effective.sftp_enabled,
            view.effective.webdav_enabled,
            view.effective.ssh_shell_enabled,
            view.effective.php_enabled,
            view.effective.php_mode,
            view.effective.cron_enabled,
            view.effective.php
        );
        let o = &view.overrides;
        println!(
            "overrides quota_mb={:?} quota_inodes={:?} bandwidth_mb={:?} cpu_quota_percent={:?} memory_limit_mb={:?} io_weight={:?} max_processes={:?} bandwidth_rate_kbps={:?} max_domains={:?} max_databases={:?} max_ssh_keys={:?} max_cron_jobs={:?} max_apps={:?} sftp_enabled={:?} webdav_enabled={:?} ssh_shell_enabled={:?} php_enabled={:?} php_mode={:?} cron_enabled={:?} php={:?}",
            o.quota_mb,
            o.quota_inodes,
            o.bandwidth_mb,
            o.cpu_quota_percent,
            o.memory_limit_mb,
            o.io_weight,
            o.max_processes,
            o.bandwidth_rate_kbps,
            o.max_domains,
            o.max_databases,
            o.max_ssh_keys,
            o.max_cron_jobs,
            o.max_apps,
            o.sftp_enabled,
            o.webdav_enabled,
            o.ssh_shell_enabled,
            o.php_enabled,
            o.php_mode,
            o.cron_enabled,
            o.php
        );
    }
    Ok(())
}

fn user_package(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let id = super::resolve_user(store, required(args, 1, "user")?)?;
    let requested = required(args, 2, "package or `none`")?;
    only_json_tail(
        args,
        3,
        "usage: user package <username|id> <package|none> [--json]",
    )?;
    let package_id = if requested == "none" {
        None
    } else {
        Some(super::resolve_package(store, requested)?)
    };
    control::set_user_package(store, config, id, package_id, None, super::now()?)?;
    let view = control::user_limits(store, id)?;
    output_limits(args, &view)
}

fn user_overrides(store: &store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let id = super::resolve_user(store, required(args, 1, "user")?)?;
    only_json_tail(args, 2, "usage: user overrides <username|id> [--json]")?;
    let view = control::user_limits(store, id)?;
    output_limits(args, &view)
}

fn user_override(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let id = super::resolve_user(store, required(args, 1, "user")?)?;
    let mut patch = control::OverridePatch::default();
    let mut clear_all = false;
    let mut index = 2;
    let mut changed = false;
    while index < args.len() {
        let flag = args[index].as_str();
        if flag == "--clear" {
            clear_all = true;
            changed = true;
            index += 1;
            continue;
        }
        if flag == "--json" {
            index += 1;
            continue;
        }
        let value = || -> Result<&str, Box<dyn Error>> {
            args.get(index + 1)
                .map(String::as_str)
                .ok_or_else(|| format!("{flag} needs a value").into())
        };
        if matches!(
            flag,
            "--sftp-enabled"
                | "--webdav-enabled"
                | "--ssh-shell-enabled"
                | "--php-enabled"
                | "--cron-enabled"
        ) {
            let value = if let Some(next) = args.get(index + 1) {
                if matches!(next.as_str(), "true" | "false" | "yes" | "no" | "1" | "0") {
                    index += 2;
                    parse_bool(next)?
                } else {
                    index += 1;
                    true
                }
            } else {
                index += 1;
                true
            };
            match flag {
                "--sftp-enabled" => patch.sftp_enabled = Some(Some(value)),
                "--webdav-enabled" => patch.webdav_enabled = Some(Some(value)),
                "--ssh-shell-enabled" => patch.ssh_shell_enabled = Some(Some(value)),
                "--php-enabled" => patch.php_enabled = Some(Some(value)),
                _ => patch.cron_enabled = Some(Some(value)),
            }
            changed = true;
            continue;
        }
        match flag {
            "--quota-mb" => patch.quota_mb = Some(Some(value()?.parse()?)),
            "--quota-inodes" => patch.quota_inodes = Some(Some(value()?.parse()?)),
            "--bandwidth-mb" => patch.bandwidth_mb = Some(Some(value()?.parse()?)),
            "--cpu-quota-percent" => patch.cpu_quota_percent = Some(Some(value()?.parse()?)),
            "--memory-limit-mb" => patch.memory_limit_mb = Some(Some(value()?.parse()?)),
            "--io-weight" => patch.io_weight = Some(Some(value()?.parse()?)),
            "--max-processes" => patch.max_processes = Some(Some(value()?.parse()?)),
            "--bandwidth-rate-kbps" => patch.bandwidth_rate_kbps = Some(Some(value()?.parse()?)),
            "--max-domains" => patch.max_domains = Some(Some(value()?.parse()?)),
            "--max-databases" => patch.max_databases = Some(Some(value()?.parse()?)),
            "--max-ssh-keys" => patch.max_ssh_keys = Some(Some(value()?.parse()?)),
            "--max-cron-jobs" => patch.max_cron_jobs = Some(Some(value()?.parse()?)),
            "--max-apps" => patch.max_apps = Some(Some(value()?.parse()?)),
            "--php-mode" => patch.php_mode = Some(Some(value()?.to_string())),
            "--php" => patch.php = Some(Some(value()?.to_string())),
            "--clear-quota-mb" => patch.quota_mb = Some(None),
            "--clear-quota-inodes" => patch.quota_inodes = Some(None),
            "--clear-bandwidth-mb" => patch.bandwidth_mb = Some(None),
            "--clear-cpu-quota-percent" => patch.cpu_quota_percent = Some(None),
            "--clear-memory-limit-mb" => patch.memory_limit_mb = Some(None),
            "--clear-io-weight" => patch.io_weight = Some(None),
            "--clear-max-processes" => patch.max_processes = Some(None),
            "--clear-bandwidth-rate-kbps" => patch.bandwidth_rate_kbps = Some(None),
            "--clear-max-domains" => patch.max_domains = Some(None),
            "--clear-max-databases" => patch.max_databases = Some(None),
            "--clear-max-ssh-keys" => patch.max_ssh_keys = Some(None),
            "--clear-max-cron-jobs" => patch.max_cron_jobs = Some(None),
            "--clear-max-apps" => patch.max_apps = Some(None),
            "--clear-sftp-enabled" => patch.sftp_enabled = Some(None),
            "--clear-webdav-enabled" => patch.webdav_enabled = Some(None),
            "--clear-ssh-shell-enabled" => patch.ssh_shell_enabled = Some(None),
            "--clear-php-enabled" => patch.php_enabled = Some(None),
            "--clear-php-mode" => patch.php_mode = Some(None),
            "--clear-cron-enabled" => patch.cron_enabled = Some(None),
            "--clear-php" => patch.php = Some(None),
            other => return Err(format!("unknown override option `{other}`").into()),
        }
        changed = true;
        index += if flag.starts_with("--clear-") { 1 } else { 2 };
    }
    if !changed {
        return Err("user override needs at least one option".into());
    }
    control::update_user_overrides(store, config, id, &patch, clear_all, None, super::now()?)?;
    let view = control::user_limits(store, id)?;
    output_limits(args, &view)
}

fn required<'a>(args: &'a [String], index: usize, name: &str) -> Result<&'a str, Box<dyn Error>> {
    args.get(index)
        .map(String::as_str)
        .ok_or_else(|| format!("{name} is required").into())
}

fn read_password(allow_weak: bool) -> Result<String, Box<dyn Error>> {
    if io::stdin().is_terminal() {
        read_password_interactive(allow_weak)
    } else {
        let password = read_password_line()?;
        auth::validate_password_with_policy(&password, allow_weak)?;
        Ok(password)
    }
}

fn read_password_line() -> Result<String, Box<dyn Error>> {
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    Ok(line)
}

fn read_hidden(prompt: &str) -> Result<String, Box<dyn Error>> {
    let fd = rustix::stdio::stdin();
    let original = tcgetattr(fd)?;
    let mut hidden = original.clone();
    hidden.local_modes.remove(LocalModes::ECHO);
    write!(io::stderr(), "{prompt}")?;
    io::stderr().flush()?;
    tcsetattr(fd, OptionalActions::Now, &hidden)?;
    let password = read_password_line();
    let restore = tcsetattr(fd, OptionalActions::Now, &original);
    let _ = writeln!(io::stderr());
    restore?;
    password
}

fn read_password_interactive(allow_weak: bool) -> Result<String, Box<dyn Error>> {
    const ATTEMPTS: usize = 3;
    for attempt in 1..=ATTEMPTS {
        let first = read_hidden("New password: ")?;
        if let Err(error) = auth::validate_password_with_policy(&first, allow_weak) {
            eprintln!("r3panel: {error}");
            if attempt == ATTEMPTS {
                return Err(error.into());
            }
            continue;
        }
        let second = read_hidden("Retype new password: ")?;
        if first != second {
            eprintln!("Sorry, passwords do not match.");
            if attempt == ATTEMPTS {
                return Err("passwords do not match".into());
            }
            continue;
        }
        return Ok(first);
    }
    Err("password setup cancelled".into())
}

fn output(
    args: &[String],
    json_value: serde_json::Value,
    human: &str,
) -> Result<(), Box<dyn Error>> {
    if super::json_flag(args) {
        super::print_json(json_value);
    } else {
        println!("{human}");
    }
    Ok(())
}
