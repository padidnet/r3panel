//! r3panel: a minimal, auditable shared hosting panel.
//!
//! The binary has no network listener. It is a control plane: it owns panel
//! state, provisions tenants, and generates configuration for nginx, php-fpm
//! and systemd. Public traffic never enters this process.

#![forbid(unsafe_code)]

use r3panel::modes::{
    create_directory, normalize_directory, normalize_file, octal, DirectoryMode, DATABASE_MODE,
};
use r3panel::{config, control, domains, names, present, store, tenants};
#[path = "r3panel/users.rs"]
mod users;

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
  serve                           run the unix-socket JSON API
  user add|password|list|disable|enable|grant|revoke ...
                                  manage panel users; passwords are read from stdin
  tenant list                     list tenants
  tenant add <username> [--php V] [--quota-mb N]
                                  create a tenant and allocate its id
  tenant start <id>               provision or restart a tenant
  tenant stop <id>                stop web requests and cron (files stay accessible)
  tenant delete <id> --yes        soft-delete; purged after the retention period
  tenant rename <id> <username>   change the display label
  tenant key list <id>            list SSH public keys
  tenant key add <id> <name> <public-key...>
                                  install an SSH public key (quote the key)
  tenant key remove <id> <key-id> remove an SSH public key
  domain add <id> <host>          bind a hostname to a tenant
  domain verify <host>            queue a DNS verification attempt
  domain remove <host>            unbind a hostname
  domain list                     list bindings and status

Options:
  --config PATH                   configuration file (default /etc/r3panel/r3panel.conf)
  --json                          machine-readable output (init, doctor, tenant, domain, user)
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
        "user" => users::run(&config_path, &rest[1..]),
        "serve" => r3panel::serve::serve(&config_path),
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
                print_json(json!(tenants
                    .iter()
                    .map(present::tenant)
                    .collect::<Vec<_>>()));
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
        Some("start") => transition(&config, &mut store, args, control::TenantAction::Start),
        Some("stop") => transition(&config, &mut store, args, control::TenantAction::Stop),
        Some("delete") => {
            if !args.iter().any(|arg| arg == "--yes") {
                return Err("tenant delete requires --yes".into());
            }
            transition(&config, &mut store, args, control::TenantAction::Delete)
        }
        Some("rename") => {
            let id = parse_id(args.get(1).ok_or("tenant rename needs an id")?)?;
            let username = args.get(2).ok_or("tenant rename needs a username")?;
            let tenant = control::rename_tenant(&mut store, id, username, None, now()?)?;
            if json_flag(args) {
                print_json(json!({ "id": tenant.id, "username": tenant.username }));
            } else {
                println!("tenant {} username={}", tenant.id, tenant.username);
            }
            Ok(())
        }
        Some("key") => tenant_key(&config, &mut store, &args[1..]),
        _ => Err(
            "usage: tenant list | tenant add <username> | tenant start <id> | \
                  tenant stop <id> | tenant delete <id> --yes | tenant rename <id> <username> | \
                  tenant key list|add|remove ..."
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
    let tenant = control::create_tenant(
        store,
        config,
        &store::NewTenant {
            username,
            php,
            quota_mb,
        },
        None,
        now()?,
    )?;

    if json {
        print_json(present::tenant(&tenant));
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

fn tenant_key(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let json = json_flag(args);
    let args: Vec<&String> = args.iter().filter(|arg| arg.as_str() != "--json").collect();
    match args.first().map(|arg| arg.as_str()) {
        Some("list") => {
            let id = parse_id(args.get(1).ok_or("tenant key list needs a tenant id")?)?;
            if store.tenant(id)?.is_none() {
                return Err(format!("tenant {id} does not exist").into());
            }
            let keys = store.tenant_keys(id)?;
            if json {
                print_json(json!(keys
                    .iter()
                    .map(present::tenant_key)
                    .collect::<Vec<_>>()));
            } else {
                for key in keys {
                    println!(
                        "{} {} {} {}",
                        key.id, key.tenant_id, key.name, key.fingerprint
                    );
                }
            }
            Ok(())
        }
        Some("add") => {
            let id = parse_id(args.get(1).ok_or("tenant key add needs a tenant id")?)?;
            let name = args.get(2).ok_or("tenant key add needs a name")?;
            let key_parts: Vec<&str> = args
                .iter()
                .skip(3)
                .map(|arg| arg.as_str())
                .collect();
            if key_parts.is_empty() {
                return Err("tenant key add needs a public key".into());
            }
            let public_key = key_parts.join(" ");
            let key = control::add_tenant_key(
                store,
                config,
                id,
                name,
                &public_key,
                None,
                now()?,
            )?;
            if json {
                print_json(present::tenant_key(&key));
            } else {
                println!(
                    "key {} tenant={} name={} fingerprint={}",
                    key.id, key.tenant_id, key.name, key.fingerprint
                );
            }
            Ok(())
        }
        Some("remove") => {
            let id = parse_id(args.get(1).ok_or("tenant key remove needs a tenant id")?)?;
            let key_id: i64 = args
                .get(2)
                .ok_or("tenant key remove needs a key id")?
                .parse()
                .map_err(|_| "key id must be a number")?;
            if key_id <= 0 {
                return Err("key id must be positive".into());
            }
            control::remove_tenant_key(store, config, id, key_id, None, now()?)?;
            if json {
                print_json(json!({ "id": key_id, "removed": true }));
            } else {
                println!("key {key_id} removed from tenant {id}");
            }
            Ok(())
        }
        _ => Err("usage: tenant key list <id> | tenant key add <id> <name> <public-key> | tenant key remove <id> <key-id>".into()),
    }
}

fn domain(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    match args.first().map(String::as_str) {
        Some("add") => {
            let id = parse_id(args.get(1).ok_or("domain add needs a tenant id")?)?;
            let host = args.get(2).ok_or("domain add needs a host")?;
            let domain = control::create_domain(&mut store, &config, id, host, None, now()?)?;
            if json_flag(args) {
                print_json(present::domain(&domain));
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
            let host = args.get(1).ok_or("domain verify needs a host")?;
            let (host, tenant_id) = control::verify_domain(&mut store, &config, host, None, now()?)?;
            if json_flag(args) {
                print_json(json!({ "host": host, "tenant_id": tenant_id, "queued": true }));
            } else {
                println!("verification queued for {host}");
            }
            Ok(())
        }
        Some("remove") => {
            let host = args.get(1).ok_or("domain remove needs a host")?;
            let (host, _) = control::delete_domain(&mut store, &config, host, None, now()?)?;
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
                print_json(json!(domains.iter().map(present::domain).collect::<Vec<_>>()));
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
    action: control::TenantAction,
) -> Result<(), Box<dyn Error>> {
    let id = parse_id(args.get(1).ok_or("this command needs a tenant id")?)?;
    let tenant = control::tenant_action(store, config, id, action, None, now()?)?;
    if json_flag(args) {
        print_json(json!({ "id": tenant.id, "state": tenant.state }));
    } else {
        println!("tenant {} state={}", tenant.id, tenant.state);
    }
    Ok(())
}

fn json_flag(args: &[String]) -> bool {
    args.iter().any(|argument| argument == "--json")
}

fn print_json(value: Value) {
    println!("{value}");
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
