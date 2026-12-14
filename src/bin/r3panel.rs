//! r3panel: a minimal, auditable shared hosting panel.
//!
//! The binary has no network listener. It is a control plane: it owns panel
//! state, provisions tenants, and generates configuration for nginx, php-fpm
//! and systemd. Public traffic never enters this process.

#![forbid(unsafe_code)]

use r3panel::modes::{
    create_directory, normalize_directory, normalize_file, octal, DirectoryMode, DATABASE_MODE,
};
use r3panel::{config, domains, names, queue, quota, store, tenants, token};
use serde_json::{json, Value};

use std::env;
use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "\
r3panel <command>

Commands:
  init                            create or normalize directories and the panel database
  doctor [--fix]                  check configuration, state and paths; --fix repairs
                                  panel-owned directories and the database
  version                         print the version
  tenant list                     list tenants
  tenant add <username> [--php V] [--quota-mb N]
                                  create a tenant and allocate its id
  tenant start <id>               provision or restart a tenant
  tenant stop <id>                stop requests and cron
  tenant delete <id> --yes        soft-delete; purged after the retention period
  tenant rename <id> <username>   change the display label
  domain add <id> <host>          bind a hostname to a tenant
  domain verify <host>            queue a DNS verification attempt
  domain remove <host>            unbind a hostname
  domain list                     list bindings and status

Options:
  --config PATH                   configuration file (default /etc/r3panel/r3panel.conf)
  --json                          machine-readable output (init, doctor, tenant, domain)
  --fix                           with doctor: create missing panel-owned paths, repair
                                  their modes, and create the database
";

/// Doctor found a failed check; the report has already been printed.
#[derive(Debug)]
struct ReportedFailure;

impl std::fmt::Display for ReportedFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "one or more checks failed")
    }
}

impl std::error::Error for ReportedFailure {}

fn main() -> ExitCode {
    let json_mode = env::args().any(|argument| argument == "--json");
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.downcast_ref::<ReportedFailure>().is_some() => ExitCode::FAILURE,
        Err(error) => {
            if json_mode {
                eprintln!("{}", json!({ "error": error.to_string() }));
            } else {
                eprintln!("r3panel: {error}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<(), Box<dyn Error>> {
    let (config_path, rest) = split_config(args)?;
    if rest.is_empty() {
        print!("{USAGE}");
        return Ok(());
    }
    match rest[0].as_str() {
        "help" | "--help" | "-h" => {
            print!("{USAGE}");
            Ok(())
        }
        "version" | "--version" | "-V" => {
            println!("r3panel {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "init" => init(&config_path, json_flag(&rest)),
        "doctor" => doctor(
            &config_path,
            json_flag(&rest),
            rest.iter().any(|argument| argument == "--fix"),
        ),
        "tenant" => tenant(&config_path, &rest[1..]),
        "domain" => domain(&config_path, &rest[1..]),
        other => Err(format!("unknown command `{other}` (try `r3panel help`)").into()),
    }
}

fn split_config(args: Vec<String>) -> Result<(PathBuf, Vec<String>), Box<dyn Error>> {
    let mut config = env::var_os("R3PANEL_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(config::DEFAULT_PATH));
    let mut rest = Vec::new();
    let mut iter = args.into_iter();
    while let Some(argument) = iter.next() {
        if argument == "--config" {
            config = PathBuf::from(iter.next().ok_or("--config needs a path")?);
        } else if let Some(value) = argument.strip_prefix("--config=") {
            config = PathBuf::from(value);
        } else {
            rest.push(argument);
        }
    }
    Ok((config, rest))
}

fn init(config_path: &Path, json: bool) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let mut directories = Vec::new();

    let (created, normalized) = create_directory(&config.state_dir, 0o750)?;
    directories.push(DirectoryMode::new(
        "state_dir",
        &config.state_dir,
        0o750,
        created,
        normalized,
    ));
    // Tenants traverse the runtime root to reach their cron wrapper; each
    // tenant directory inside it stays 0750.
    let (created, normalized) = create_directory(&config.run_dir, 0o751)?;
    directories.push(DirectoryMode::new(
        "run_dir",
        &config.run_dir,
        0o751,
        created,
        normalized,
    ));
    if !config.tenant_root.is_dir() {
        return Err(format!(
            "tenant root {} must exist (see deploy/README.md)",
            config.tenant_root.display()
        )
        .into());
    }
    let normalized = normalize_directory(&config.tenant_root, 0o755)?;
    directories.push(DirectoryMode::new(
        "tenant_root",
        &config.tenant_root,
        0o755,
        false,
        normalized,
    ));
    let queue_dir = config.queue_dir();
    let (created, normalized) = create_directory(&queue_dir, 0o700)?;
    directories.push(DirectoryMode::new(
        "queue", &queue_dir, 0o700, created, normalized,
    ));

    let database = config.state_dir.join("state.db");
    if database.exists() {
        // Normalize before opening so a too-restrictive mode cannot block init.
        normalize_file(&database, DATABASE_MODE)?;
    }
    let mut store = store::Store::open(&database)?;
    let version = store.migrate()?;
    drop(store);
    normalize_file(&database, DATABASE_MODE)?;
    if json {
        print_json(init_json(config_path, &config, version, &directories));
    } else {
        println!("initialised {}", config.state_dir.display());
        println!("database    {} (schema {version})", database.display());
        println!("tenants     {}", config.tenant_root.display());
    }
    Ok(())
}

/// One doctor check.
struct Check {
    name: &'static str,
    path: String,
    status: &'static str,
    schema: Option<i64>,
    mode: Option<u32>,
    expected_mode: Option<u32>,
    fixed: bool,
    created: bool,
    error: Option<String>,
}

fn ensure_directory(path: &Path, mode: u32) -> Result<bool, String> {
    match fs::metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(false),
        Ok(_) => Err("not a directory".to_string()),
        Err(_) => {
            fs::create_dir_all(path).map_err(|error| error.to_string())?;
            fs::set_permissions(path, fs::Permissions::from_mode(mode))
                .map_err(|error| error.to_string())?;
            Ok(true)
        }
    }
}

fn ensure_database(path: &Path) -> Result<i64, String> {
    let mut store = store::Store::open(path).map_err(|error| error.to_string())?;
    store.migrate().map_err(|error| error.to_string())
}

fn directory_check(
    name: &'static str,
    path: &Path,
    expected_mode: u32,
    fix: bool,
    create: bool,
) -> Check {
    let (mut status, mut mode) = match fs::metadata(path) {
        Ok(meta) if meta.is_dir() => ("ok", Some(meta.permissions().mode() & 0o777)),
        Ok(_) => ("not_a_directory", None),
        Err(_) => ("missing", None),
    };
    if status == "ok" && mode != Some(expected_mode) {
        status = "wrong_mode";
    }
    let mut fixed = false;
    let mut created = false;
    let mut error = None;
    if fix && status == "missing" && create {
        match ensure_directory(path, expected_mode) {
            Ok(did_create) => {
                created = did_create;
                fixed = did_create;
                status = "ok";
                mode = Some(expected_mode);
            }
            Err(message) => error = Some(message),
        }
    } else if fix && status == "wrong_mode" {
        match fs::set_permissions(path, fs::Permissions::from_mode(expected_mode)) {
            Ok(()) => {
                fixed = true;
                status = "ok";
                mode = Some(expected_mode);
            }
            Err(failure) => error = Some(failure.to_string()),
        }
    }
    Check {
        name,
        path: path.display().to_string(),
        status,
        schema: None,
        mode,
        expected_mode: Some(expected_mode),
        fixed,
        created,
        error,
    }
}

fn database_check(path: &Path, fix: bool) -> Check {
    let mut status = "missing";
    let mut schema = None;
    let mut mode = fs::metadata(path)
        .ok()
        .map(|meta| meta.permissions().mode() & 0o777);
    let mut fixed = false;
    let mut created = false;
    let mut error = None;

    if path.exists() {
        // Repair the mode before opening: a too-restrictive database must not
        // prevent the fix from running.
        if fix && mode != Some(DATABASE_MODE) {
            match normalize_file(path, DATABASE_MODE) {
                Ok(_) => {
                    mode = Some(DATABASE_MODE);
                    fixed = true;
                }
                Err(failure) => error = Some(failure.to_string()),
            }
        }
        match ensure_database(path) {
            Ok(version) => {
                schema = Some(version);
                status = if mode == Some(DATABASE_MODE) {
                    "ok"
                } else {
                    "wrong_mode"
                };
            }
            Err(message) => {
                status = "error";
                error = Some(match error {
                    Some(mode_error) => format!("{mode_error}; {message}"),
                    None => message,
                });
            }
        }
    } else if fix {
        match ensure_database(path) {
            Ok(version) => {
                schema = Some(version);
                created = true;
                match normalize_file(path, DATABASE_MODE) {
                    Ok(_) => {
                        status = "ok";
                        mode = Some(DATABASE_MODE);
                        fixed = true;
                    }
                    Err(failure) => {
                        status = "wrong_mode";
                        mode = fs::metadata(path)
                            .ok()
                            .map(|meta| meta.permissions().mode() & 0o777);
                        error = Some(failure.to_string());
                    }
                }
            }
            Err(message) => error = Some(message),
        }
    }

    Check {
        name: "database",
        path: path.display().to_string(),
        status,
        schema,
        mode,
        expected_mode: Some(DATABASE_MODE),
        fixed,
        created,
        error,
    }
}

fn doctor(config_path: &Path, json: bool, fix: bool) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let checks = vec![
        directory_check("state_dir", &config.state_dir, 0o750, fix, true),
        directory_check("run_dir", &config.run_dir, 0o751, fix, true),
        // The tenant root is an operator-provided mount point; init refuses to
        // create it, and --fix must not mask a missing or unmounted filesystem.
        // Its mode is still repaired when it exists.
        directory_check("tenant_root", &config.tenant_root, 0o755, fix, false),
        database_check(&database, fix),
        directory_check("queue", &config.queue_dir(), 0o700, fix, true),
        Check {
            name: "nginx_map",
            path: config.nginx_map.display().to_string(),
            status: if config.nginx_map.exists() {
                "ok"
            } else {
                "missing"
            },
            schema: None,
            mode: None,
            expected_mode: None,
            fixed: false,
            created: false,
            error: None,
        },
    ];

    let ok = checks.iter().all(|check| check.status == "ok");
    if json {
        print_json(doctor_json(config_path, &checks, fix));
    } else {
        println!("config        {}", config_path.display());
        for check in &checks {
            let label = if check.name == "nginx_map" {
                "nginx map"
            } else {
                check.name
            };
            let suffix = check
                .error
                .as_ref()
                .map(|error| format!(" (fix failed: {error})"))
                .unwrap_or_default();
            match (check.name, check.status) {
                ("database", "ok") => println!(
                    "database      {} schema {}{}",
                    check.path,
                    check.schema.unwrap_or(0),
                    if check.created {
                        " (created)"
                    } else if check.fixed {
                        " (mode repaired)"
                    } else {
                        ""
                    }
                ),
                ("database", "wrong_mode") => println!(
                    "database      {} schema {} mode {} (expected {}){suffix}",
                    check.path,
                    check.schema.unwrap_or(0),
                    check.mode.map(octal).unwrap_or_else(|| "?".to_string()),
                    check
                        .expected_mode
                        .map(octal)
                        .unwrap_or_else(|| "?".to_string())
                ),
                ("database", "error") => {
                    println!("database      {} error{suffix}", check.path)
                }
                ("database", "missing") if suffix.is_empty() => {
                    println!("database      {} missing (run init)", check.path)
                }
                ("database", "missing") => println!("database      {} missing{suffix}", check.path),
                ("queue", "missing") if suffix.is_empty() => {
                    println!("queue         {} missing (run init)", check.path)
                }
                ("queue", "missing") => println!("queue         {} missing{suffix}", check.path),
                ("nginx_map", "missing") => println!(
                    "nginx map     {} missing (warning; install deploy/nginx/empty.map)",
                    check.path
                ),
                (_, "ok") if check.created => {
                    println!("{label:<13} {} created", check.path)
                }
                (_, "ok") if check.fixed => {
                    println!("{label:<13} {} mode repaired", check.path)
                }
                (_, "ok") => println!("{label:<13} {} ok", check.path),
                (_, "not_a_directory") => {
                    println!("{label:<13} {} not a directory", check.path)
                }
                (_, "wrong_mode") => println!(
                    "{label:<13} {} mode {} (expected {}){suffix}",
                    check.path,
                    check.mode.map(octal).unwrap_or_else(|| "?".to_string()),
                    check
                        .expected_mode
                        .map(octal)
                        .unwrap_or_else(|| "?".to_string())
                ),
                ("tenant_root", "missing") => println!(
                    "tenant root   {} missing (create it; see deploy/README.md)",
                    check.path
                ),
                _ => println!("{label:<13} {} missing{suffix}", check.path),
            }
        }
    }
    if ok {
        Ok(())
    } else {
        Err(Box::new(ReportedFailure))
    }
}

fn init_json(
    config_path: &Path,
    config: &config::Config,
    schema: i64,
    directories: &[DirectoryMode],
) -> Value {
    json!({
        "config": config_path.display().to_string(),
        "state_dir": config.state_dir.display().to_string(),
        "database": config.state_dir.join("state.db").display().to_string(),
        "database_mode": octal(DATABASE_MODE),
        "schema": schema,
        "tenant_root": config.tenant_root.display().to_string(),
        "run_dir": config.run_dir.display().to_string(),
        "queue": config.queue_dir().display().to_string(),
        "directories": directories
            .iter()
            .map(|directory| json!({
                "name": directory.name,
                "path": directory.path.display().to_string(),
                "mode": octal(directory.mode),
                "created": directory.created,
                "normalized": directory.normalized,
            }))
            .collect::<Vec<_>>(),
    })
}

fn doctor_json(config_path: &Path, checks: &[Check], fix: bool) -> Value {
    let ok = checks.iter().all(|check| check.status == "ok");
    json!({
        "config": config_path.display().to_string(),
        "fix": fix,
        "ok": ok,
        "checks": checks
            .iter()
            .map(|check| json!({
                "name": check.name,
                "path": check.path,
                "status": check.status,
                "schema": check.schema,
                "mode": check.mode.map(octal),
                "expected_mode": check.expected_mode.map(octal),
                "fixed": check.fixed,
                "error": check.error,
            }))
            .collect::<Vec<_>>(),
    })
}

fn tenant(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    match args.first().map(String::as_str) {
        Some("list") => {
            let tenants = store.tenants()?;
            if json_flag(args) {
                print_json(json!(tenants.iter().map(tenant_json).collect::<Vec<_>>()));
            } else {
                println!(
                    "{:>6} {:<16} {:<6} {:<9} quota",
                    "id", "username", "php", "state"
                );
                for tenant in tenants {
                    println!(
                        "{:>6} {:<16} {:<6} {:<9} {} MiB",
                        tenant.id, tenant.username, tenant.php, tenant.state, tenant.quota_mb
                    );
                }
            }
            Ok(())
        }
        Some("add") => add_tenant(&config, &mut store, args),
        Some("start") => transition(&config, &mut store, args, tenants::State::Starting),
        Some("stop") => transition(&config, &mut store, args, tenants::State::Stopping),
        Some("delete") => {
            if !args.iter().any(|arg| arg == "--yes") {
                return Err("tenant delete requires --yes".into());
            }
            let id = parse_id(args.get(1).ok_or("tenant delete needs an id")?)?;
            store.remove_domains_for(id)?;
            transition(&config, &mut store, args, tenants::State::Deleting)
        }
        Some("rename") => {
            let id = parse_id(args.get(1).ok_or("tenant rename needs an id")?)?;
            let username = args.get(2).ok_or("tenant rename needs a username")?;
            tenants::validate_username(username)?;
            store.rename(id, username, now()?)?;
            if json_flag(args) {
                print_json(json!({ "id": id, "username": username }));
            } else {
                println!("tenant {id} username={username}");
            }
            Ok(())
        }
        _ => Err(
            "usage: tenant list | tenant add <username> | tenant start <id> | \
                  tenant stop <id> | tenant delete <id> --yes | tenant rename <id> <username>"
                .into(),
        ),
    }
}

fn add_tenant(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let username = args.get(1).ok_or("tenant add needs a username")?.clone();
    tenants::validate_username(&username)?;

    let mut php = "8.2".to_string();
    let mut quota_mb = 0u64;
    let mut json = false;
    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => {
                json = true;
                index += 1;
            }
            "--php" => {
                php = args.get(index + 1).ok_or("--php needs a value")?.clone();
                index += 2;
            }
            "--quota-mb" => {
                quota_mb = args
                    .get(index + 1)
                    .ok_or("--quota-mb needs a value")?
                    .parse()?;
                index += 2;
            }
            other => return Err(format!("unknown option `{other}`").into()),
        }
    }
    tenants::validate_php(&php)?;
    quota::validate(quota_mb)?;

    let tenant = store.add_tenant(
        &store::NewTenant {
            username,
            php,
            quota_mb,
        },
        now()?,
        config.id_base,
        &config.tenant_root,
    )?;
    store.set_state(tenant.id, tenants::State::Starting, now()?)?;
    queue::enqueue(&config.run_dir, tenant.id)?;
    let tenant = store
        .tenant(tenant.id)?
        .ok_or("tenant vanished after insert")?;

    if json {
        print_json(tenant_json(&tenant));
    } else {
        println!(
            "tenant {} username={} state={}",
            tenant.id, tenant.username, tenant.state
        );
        println!("  tree   {}", tenant.root);
        println!("  user   {}", names::unix_user(tenant.id));
        println!("  db     {}", names::database(tenant.id));
        println!("  timer  {}", names::cron_timer(tenant.id));
    }
    Ok(())
}

fn domain(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    match args.first().map(String::as_str) {
        Some("add") => {
            let id = parse_id(args.get(1).ok_or("domain add needs a tenant id")?)?;
            let host = domains::normalize(args.get(2).ok_or("domain add needs a host")?)?;
            if store.tenant(id)?.is_none() {
                return Err(format!("tenant {id} does not exist").into());
            }
            let new_token = token::random_hex(32)?;
            match store.add_domain(&host, id, &new_token) {
                Ok(()) => {}
                Err(store::StoreError::DuplicateDomain(_))
                    if store.domain_owner(&host)? == Some(id) => {}
                Err(error) => return Err(error.into()),
            }
            queue::enqueue(&config.run_dir, id)?;
            let domain = store.domain(&host)?.ok_or("domain vanished after insert")?;
            if json_flag(args) {
                print_json(domain_json(&domain));
            } else {
                println!("domain {} -> tenant {} ({})", domain.host, id, domain.status);
                if domain.status != "verified" {
                    println!(
                        "  add DNS TXT: {} = r3panel-verify={}",
                        domains::verification_name(&domain.host),
                        domain.token
                    );
                    println!("  then: r3panel domain verify {}", domain.host);
                }
            }
            Ok(())
        }
        Some("verify") => {
            let host = domains::normalize(args.get(1).ok_or("domain verify needs a host")?)?;
            let Some(id) = store.domain_owner(&host)? else {
                return Err(format!("domain {host} does not exist").into());
            };
            queue::enqueue(&config.run_dir, id)?;
            if json_flag(args) {
                print_json(json!({ "host": host, "tenant_id": id, "queued": true }));
            } else {
                println!("verification queued for {host}");
            }
            Ok(())
        }
        Some("remove") => {
            let host = domains::normalize(args.get(1).ok_or("domain remove needs a host")?)?;
            let Some(id) = store.remove_domain(&host)? else {
                return Err(format!("domain {host} does not exist").into());
            };
            queue::enqueue(&config.run_dir, id)?;
            if json_flag(args) {
                print_json(json!({ "host": host, "removed": true }));
            } else {
                println!("domain {host} removed");
            }
            Ok(())
        }
        Some("list") => {
            let domains = store.domains()?;
            if json_flag(args) {
                print_json(json!(domains.iter().map(domain_json).collect::<Vec<_>>()));
            } else {
                for domain in domains {
                    match domain.status.as_str() {
                        "verified" => {
                            println!("{} tenant={} verified", domain.host, domain.tenant_id);
                        }
                        "failing" => {
                            println!(
                                "{} tenant={} failing (routing continues during grace)",
                                domain.host, domain.tenant_id
                            );
                        }
                        _ => {
                            println!(
                                "{} tenant={} pending token={}",
                                domain.host, domain.tenant_id, domain.token
                            );
                        }
                    }
                }
            }
            Ok(())
        }
        _ => Err(
            "usage: domain add <id> <host> | domain verify <host> | domain remove <host> | domain list"
                .into(),
        ),
    }
}

fn transition(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
    state: tenants::State,
) -> Result<(), Box<dyn Error>> {
    let id = parse_id(args.get(1).ok_or("this command needs a tenant id")?)?;
    store.set_state(id, state, now()?)?;
    queue::enqueue(&config.run_dir, id)?;
    if json_flag(args) {
        print_json(json!({ "id": id, "state": state.as_str() }));
    } else {
        println!("tenant {id} state={}", state.as_str());
    }
    Ok(())
}

fn json_flag(args: &[String]) -> bool {
    args.iter().any(|argument| argument == "--json")
}

fn print_json(value: Value) {
    println!("{value}");
}

fn tenant_json(tenant: &store::Tenant) -> Value {
    json!({
        "id": tenant.id,
        "username": tenant.username,
        "php": tenant.php,
        "state": tenant.state,
        "root": tenant.root,
        "quota_mb": tenant.quota_mb,
        "quota_inodes": tenant.quota_inodes,
        "unix_user": names::unix_user(tenant.id),
        "database": names::database(tenant.id),
        "cron_timer": names::cron_timer(tenant.id),
    })
}

fn domain_json(domain: &store::Domain) -> Value {
    json!({
        "host": domain.host,
        "tenant_id": domain.tenant_id,
        "status": domain.status,
        "verify_token": domain.token,
        "txt_name": domains::verification_name(&domain.host),
        "txt_value": format!("r3panel-verify={}", domain.token),
        "verified_at": domain.verified_at,
        "checked_at": domain.checked_at,
        "failed_at": domain.failed_at,
    })
}

fn parse_id(value: &str) -> Result<i64, Box<dyn Error>> {
    let id: i64 = value.parse().map_err(|_| "tenant id must be a number")?;
    tenants::validate_id(id)?;
    Ok(id)
}

fn now() -> Result<i64, Box<dyn Error>> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64)
}

#[cfg(test)]
#[path = "r3panel/tests.rs"]
mod tests;
