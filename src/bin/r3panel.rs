//! r3panel: a minimal, auditable shared hosting panel.
//!
//! The binary has no network listener. It is a control plane: it owns panel
//! state, provisions tenants, and generates configuration for nginx, php-fpm
//! and systemd. Public traffic never enters this process.

#![forbid(unsafe_code)]

use r3panel::modes::{
    create_directory, normalize_directory, normalize_file, octal, DirectoryMode, DATABASE_MODE,
};
use r3panel::{config, control, domains, hosting, packages, present, secrets, store};
#[path = "r3panel/apps.rs"]
mod app_admin;
#[path = "r3panel/notifications.rs"]
mod notifications;
#[path = "r3panel/system.rs"]
mod sys;
#[path = "r3panel/tokens.rs"]
mod token;
#[path = "r3panel/update.rs"]
mod update;
#[path = "r3panel/users.rs"]
mod users;

use serde_json::{json, Value};

use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "\
r3panel <command>

Commands:
  init                            create or normalize directories and the panel database
  doctor [--fix]                  check configuration, state and paths; --fix repairs
                                  panel-owned directories and the database
  version                         print the version
  serve                           run the unix-socket JSON API
  openapi                         print the generated OpenAPI 3.0 document
  user add|password|list|disable|enable|start|stop|suspend|resume|delete|totp-status|display-name|bandwidth|package|overrides|override ...
                                  manage hosting users; passwords are prompted on a
                                  terminal or read from one stdin line
  package list|add|update|remove ...
                                  manage hosting package definitions and limits and feature gates
  app add|update|delete|list|start|stop|restart|deploy|logs|diagnostics <user> ...
                                  manage long-running Python/Node/Lua/PHP/binary apps
  files chmod <user> <path> <mode>
  files compress <user> <path>
  files extract <user> <path>
  files operation <user> --kind K --path P [--mode M] [--json]
                                  queue chmod/compress/extract helper file operations
  php versions [--json]           list installed PHP versions and actual enabled extensions
  php inventory [--json]          host PHP binary/service/pool/module inventory
  php status [--json]             PHP-FPM runtime, pool health, logs and EOL status
  php reload [--json]             test and reload active PHP-FPM services via helper
  status                          print panel status and resource counts
  audit [limit]                   list recent audit records (default 100, max 1000)
  metrics                         print login throttle metrics (Prometheus text)
  jobs                            list pending queue ids and active rename jobs
  tui                             run the interactive terminal UI locally
  domain add <user> <host> [--target-kind php|static|app] [--web-path PATH]
      [--php V] [--php-ini K=V]... [--php-ext EXT]... [--static] [--spa]
      [--app APP] [--port PORT] [--tls-mode off|on|redirect]
                                  bind a hostname to a php, static or app target
  domain update <user> <host> [same target options]
                                  change a domain's target, settings or app mapping
  domain route add|delete|list <user> <host> ... [--json]
                                  manage sub-path app/static routes on a domain
  domain verify <host>            queue a DNS verification attempt
  domain tls-custom <user> <host> (--cert-file PATH --key-file PATH | --clear)
                                  import or clear a customer certificate pair
  domain remove <host>            unbind a hostname
  domain list                     list bindings and status
  key list|add|remove <user> ...  manage a user's SSH public keys
  database list|add|remove|enable-password|disable-password|rotate|password ...
                                  manage prefixed MariaDB databases and optional password users
  database backups|backup-add|backup-remove <user> <db-id> ...
                                  manage recorded database backup metadata
  backup list|create|restore <user> ...
                                  manage full-account file+database backup archives
  cron list|add|remove|enable|disable <user> ...
                                  manage the user's crontab entries
  token list|add|revoke <user> ... manage scoped API tokens (secret shown once)
  notification list|read <user> ... list or mark per-user notifications read
  update <version>                queue a signed control-plane update job for
                                  the root helper
  update status                   show the latest update job
  update check                    queue a helper-backed latest-version check
  update info                     show current/latest versions, check and job

Options:
  --config PATH                   configuration file (default /etc/r3panel/r3panel.conf)
  --json                          machine-readable output (init, doctor, user, package, domain, key, database, cron, token, status, audit, metrics, jobs, update)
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
    if let Some(code) = reexec_as_state_owner() {
        return code;
    }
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
            only_json_options(&rest, 1, "usage: r3panel help")?;
            print!("{USAGE}");
            Ok(())
        }
        "version" | "--version" | "-V" => {
            no_extra_args(&rest, 1, "usage: r3panel version")?;
            println!("r3panel {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "init" => {
            only_json_options(&rest, 1, "usage: r3panel init [--json]")?;
            init(&config_path, json_flag(&rest))
        }
        "doctor" => {
            for argument in rest.iter().skip(1) {
                if !matches!(argument.as_str(), "--json" | "--fix") {
                    return Err(format!(
                        "unexpected argument `{argument}`; usage: r3panel doctor [--fix] [--json]"
                    )
                    .into());
                }
            }
            doctor(
                &config_path,
                json_flag(&rest),
                rest.iter().any(|argument| argument == "--fix"),
            )
        }
        "domain" => domain(&config_path, &rest[1..]),
        "user" => users::run(&config_path, &rest[1..]),
        "package" => package(&config_path, &rest[1..]),
        "app" => app_admin::run(&config_path, &rest[1..]),
        "files" => files_command(&config_path, &rest[1..]),
        "php" => php_command(&config_path, &rest[1..]),
        "status" | "audit" | "metrics" | "jobs" => sys::run(&config_path, &rest),
        "tui" => {
            no_extra_args(&rest, 1, "usage: r3panel tui")?;
            r3panel::tui::run(&config_path)
        }
        "key" => key(&config_path, &rest[1..]),
        "database" => database(&config_path, &rest[1..]),
        "backup" => backup(&config_path, &rest[1..]),
        "cron" => cron(&config_path, &rest[1..]),
        "token" => token::run(&config_path, &rest[1..]),
        "notification" => notifications::run(&config_path, &rest[1..]),
        "update" => update::run(&config_path, &rest[1..]),
        "serve" => {
            no_extra_args(&rest, 1, "usage: r3panel serve")?;
            r3panel::serve::serve(&config_path)
        }
        "openapi" => {
            no_extra_args(&rest, 1, "usage: r3panel openapi")?;
            print!("{}", r3panel::api::openapi_json());
            Ok(())
        }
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

fn no_extra_args<T: AsRef<str>>(
    args: &[T],
    used: usize,
    usage: &str,
) -> Result<(), Box<dyn Error>> {
    if let Some(extra) = args.get(used) {
        return Err(format!("unexpected argument `{}`; {usage}", extra.as_ref()).into());
    }
    Ok(())
}

fn only_json_options(args: &[String], from: usize, usage: &str) -> Result<(), Box<dyn Error>> {
    for argument in args.iter().skip(from) {
        if argument != "--json" {
            return Err(format!("unexpected argument `{argument}`; {usage}").into());
        }
    }
    Ok(())
}

fn config_path_from_args(args: &[OsString]) -> PathBuf {
    let mut config = env::var_os("R3PANEL_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(config::DEFAULT_PATH));
    let mut iter = args.iter();
    while let Some(argument) = iter.next() {
        if argument == OsStr::new("--config") {
            if let Some(value) = iter.next() {
                config = PathBuf::from(value);
            }
        } else if let Some(value) = argument
            .to_str()
            .and_then(|argument| argument.strip_prefix("--config="))
        {
            config = PathBuf::from(value);
        }
    }
    config
}

/// Root CLI invocations (`sudo r3panel user add ...`) run as the owner of the
/// panel state directory so SQLite/WAL and queue files never become root-owned.
fn reexec_as_state_owner() -> Option<ExitCode> {
    if rustix::process::geteuid().as_raw() != 0 {
        return None;
    }
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let config_path = config_path_from_args(&args);
    let config = config::Config::load(&config_path).ok()?;
    let metadata = fs::metadata(&config.state_dir).ok()?;
    let (uid, gid) = (metadata.uid(), metadata.gid());
    if uid == 0 {
        return None;
    }
    let executable = env::current_exe().ok()?;
    match Command::new(executable)
        .args(&args)
        .uid(uid)
        .gid(gid)
        .status()
    {
        Ok(status) if status.success() => Some(ExitCode::SUCCESS),
        Ok(status) => Some(ExitCode::from(
            status
                .code()
                .and_then(|code| u8::try_from(code).ok())
                .unwrap_or(1),
        )),
        Err(error) => {
            eprintln!("r3panel: cannot drop to panel state owner: {error}");
            Some(ExitCode::FAILURE)
        }
    }
}

fn resolve_user(store: &store::Store, value: &str) -> Result<i64, Box<dyn Error>> {
    if let Ok(id) = value.parse::<i64>() {
        hosting::validate_id(id)?;
        return Ok(id);
    }
    if let Ok(username) = hosting::validate_username(value) {
        if let Some(user) = store.user_by_login(&username)? {
            return Ok(user.id);
        }
    }
    Err(format!("user `{value}` does not exist").into())
}

fn resolve_package(store: &store::Store, value: &str) -> Result<i64, Box<dyn Error>> {
    if let Ok(id) = value.parse::<i64>() {
        if id > 0 {
            return store
                .package_by_id(id)?
                .map(|package| package.id)
                .ok_or_else(|| format!("package {id} does not exist").into());
        }
    }
    let name = packages::validate_name(value)?;
    store
        .package_by_name(&name)?
        .map(|package| package.id)
        .ok_or_else(|| format!("package `{value}` does not exist").into())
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
    secrets::SecretKey::ensure(&config.state_dir)?;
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
    if !config.user_root.is_dir() {
        return Err(format!(
            "user home root {} must exist (see docs/deployment.md)",
            config.user_root.display()
        )
        .into());
    }
    let normalized = normalize_directory(&config.user_root, 0o711)?;
    directories.push(DirectoryMode::new(
        "user_root",
        &config.user_root,
        0o711,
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
        println!("user home   {}", config.user_root.display());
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
        directory_check("user_root", &config.user_root, 0o711, fix, false),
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
                    "nginx map     {} missing (warning; reinstall with scripts/install.sh)",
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
                ("user_root", "missing") => println!(
                    "tenant root   {} missing (create it; see docs/deployment.md)",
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
        "user_root": config.user_root.display().to_string(),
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

fn package(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    let json = json_flag(args);
    let args: Vec<&String> = args.iter().filter(|arg| arg.as_str() != "--json").collect();
    match args.first().map(|arg| arg.as_str()) {
        Some("list") => {
            no_extra_args(&args, 1, "usage: package list [--json]")?;
            let packages = control::list_packages(&store)?;
            if json {
                print_json(json!(packages
                    .iter()
                    .map(present::package)
                    .collect::<Vec<_>>()));
            } else {
                for package in packages {
                    println!(
                        "{} {} quota_mb={} quota_inodes={} bandwidth_mb={} cpu_quota_percent={} memory_limit_mb={} io_weight={} max_processes={} bandwidth_rate_kbps={} max_domains={} max_databases={} max_ssh_keys={} max_cron_jobs={} sftp_enabled={} webdav_enabled={} ssh_shell_enabled={} php_enabled={} php_mode={} max_apps={} cron_enabled={} php={}",
                        package.id,
                        package.name,
                        package.quota_mb,
                        package.quota_inodes,
                        package.bandwidth_mb,
                        package.cpu_quota_percent,
                        package.memory_limit_mb,
                        package.io_weight,
                        package.max_processes,
                        package.bandwidth_rate_kbps,
                        package.max_domains,
                        package.max_databases,
                        package.max_ssh_keys,
                        package.max_cron_jobs,
                        package.sftp_enabled,
                        package.webdav_enabled,
                        package.ssh_shell_enabled,
                        package.php_enabled,
                        package.php_mode,
                        package.max_apps,
                        package.cron_enabled,
                        package.default_php
                    );
                }
            }
            Ok(())
        }
        Some("add") | Some("update") => {
            let adding = args[0] == "add";
            let target = args.get(1).ok_or("package add/update needs a name or id")?;
            let existing: Option<packages::Package> = if adding {
                None
            } else {
                let id = resolve_package(&store, target)?;
                Some(
                    store
                        .package_by_id(id)?
                        .ok_or_else(|| format!("package `{target}` does not exist"))?,
                )
            };
            let mut fields = packages::PackageFields {
                name: if adding {
                    target.to_string()
                } else {
                    existing
                        .as_ref()
                        .map(|package| package.name.clone())
                        .unwrap_or_else(|| target.to_string())
                },
                quota_mb: existing.as_ref().map_or(0, |package| package.quota_mb),
                quota_inodes: existing.as_ref().map_or(0, |package| package.quota_inodes),
                bandwidth_mb: existing.as_ref().map_or(0, |package| package.bandwidth_mb),
                cpu_quota_percent: existing
                    .as_ref()
                    .map_or(0, |package| package.cpu_quota_percent),
                memory_limit_mb: existing
                    .as_ref()
                    .map_or(0, |package| package.memory_limit_mb),
                io_weight: existing.as_ref().map_or(0, |package| package.io_weight),
                max_processes: existing.as_ref().map_or(0, |package| package.max_processes),
                bandwidth_rate_kbps: existing
                    .as_ref()
                    .map_or(0, |package| package.bandwidth_rate_kbps),
                max_domains: existing.as_ref().map_or(1, |package| package.max_domains),
                max_databases: existing.as_ref().map_or(1, |package| package.max_databases),
                max_ssh_keys: existing.as_ref().map_or(0, |package| package.max_ssh_keys),
                max_cron_jobs: existing.as_ref().map_or(0, |package| package.max_cron_jobs),
                sftp_enabled: existing.as_ref().is_none_or(|package| package.sftp_enabled),
                webdav_enabled: existing.as_ref().is_none_or(|package| package.webdav_enabled),
                ssh_shell_enabled: existing
                    .as_ref()
                    .is_some_and(|package| package.ssh_shell_enabled),
                php_enabled: existing.as_ref().is_none_or(|package| package.php_enabled),
                php_mode: existing
                    .as_ref()
                    .map(|package| package.php_mode.clone())
                    .unwrap_or_else(|| "shared".to_string()),
                max_apps: existing.as_ref().map_or(0, |package| package.max_apps),
                cron_enabled: existing.as_ref().is_none_or(|package| package.cron_enabled),
                default_php: existing
                    .as_ref()
                    .map(|package| package.default_php.clone())
                    .or_else(|| config.php_versions.first().cloned())
                    .ok_or("no PHP versions are configured")?,
            };
            let mut index = 2;
            while index < args.len() {
                let flag = args[index].as_str();
                if matches!(
                    flag,
                    "--sftp-enabled"
                        | "--webdav-enabled"
                        | "--ssh-shell-enabled"
                        | "--php-enabled"
                        | "--cron-enabled"
                ) {
                    let value = cli_bool_option(&args, &mut index, flag)?;
                    match flag {
                        "--sftp-enabled" => fields.sftp_enabled = value,
                        "--webdav-enabled" => fields.webdav_enabled = value,
                        "--ssh-shell-enabled" => fields.ssh_shell_enabled = value,
                        "--php-enabled" => fields.php_enabled = value,
                        _ => fields.cron_enabled = value,
                    }
                    continue;
                }
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| format!("{flag} needs a value"))?;
                match flag {
                    "--name" => fields.name = value.to_string(),
                    "--quota-mb" => fields.quota_mb = value.parse()?,
                    "--quota-inodes" => fields.quota_inodes = value.parse()?,
                    "--bandwidth-mb" => fields.bandwidth_mb = value.parse()?,
                    "--cpu-quota-percent" => fields.cpu_quota_percent = value.parse()?,
                    "--memory-limit-mb" => fields.memory_limit_mb = value.parse()?,
                    "--io-weight" => fields.io_weight = value.parse()?,
                    "--max-processes" => fields.max_processes = value.parse()?,
                    "--bandwidth-rate-kbps" => fields.bandwidth_rate_kbps = value.parse()?,
                    "--max-domains" => fields.max_domains = value.parse()?,
                    "--max-databases" => fields.max_databases = value.parse()?,
                    "--max-ssh-keys" => fields.max_ssh_keys = value.parse()?,
                    "--max-cron-jobs" => fields.max_cron_jobs = value.parse()?,
                    "--max-apps" => fields.max_apps = value.parse()?,
                    "--php-mode" => fields.php_mode = value.to_string(),
                    "--default-php" | "--php" => fields.default_php = value.to_string(),
                    other => return Err(format!("unknown package option `{other}`").into()),
                }
                index += 2;
            }
            let package = if adding {
                control::add_package(&mut store, &config, &fields, None, now()?)?
            } else {
                let id = existing
                    .as_ref()
                    .map(|package| package.id)
                    .ok_or("package update needs an existing package")?;
                control::update_package(&mut store, &config, id, &fields, None, now()?)?
            };
            if json {
                print_json(present::package(&package));
            } else {
                println!(
                    "package {} {} quota_mb={} php={}",
                    package.id, package.name, package.quota_mb, package.default_php
                );
            }
            Ok(())
        }
        Some("remove") => {
            let target = args.get(1).ok_or("package remove needs a name or id")?;
            no_extra_args(
                &args,
                2,
                "usage: package remove <name|id> [--json]",
            )?;
            let id = resolve_package(&store, target)?;
            control::remove_package(&mut store, id, None, now()?)?;
            if json {
                print_json(json!({ "id": id, "removed": true }));
            } else {
                println!("package {id} removed");
            }
            Ok(())
        }
        _ => Err("usage: package list | package add <name> [--quota-mb N] [--quota-inodes N] [--bandwidth-mb N] [--cpu-quota-percent N] [--memory-limit-mb N] [--io-weight N] [--max-processes N] [--bandwidth-rate-kbps N] [--max-domains N] [--max-databases N] [--max-ssh-keys N] [--max-cron-jobs N] [--default-php V] | package update <name|id> [options] | package remove <name|id>".into()),
    }
}

fn cli_bool_option(
    args: &[&String],
    index: &mut usize,
    flag: &str,
) -> Result<bool, Box<dyn Error>> {
    if let Some(next) = args.get(*index + 1) {
        if matches!(next.as_str(), "true" | "false" | "yes" | "no" | "1" | "0") {
            *index += 2;
            return parse_bool(next);
        }
    }
    *index += 1;
    let _ = flag;
    Ok(true)
}

fn parse_domain_options(
    store: &store::Store,
    user_id: i64,
    args: &[&String],
    start: usize,
) -> Result<control::DomainOptions, Box<dyn Error>> {
    let mut options = control::DomainOptions::default();
    let mut settings: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    let mut extensions: Vec<String> = Vec::new();
    let mut settings_changed = false;
    let mut extensions_changed = false;
    let mut index = start;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = || -> Result<&str, Box<dyn Error>> {
            args.get(index + 1)
                .map(|value| value.as_str())
                .ok_or_else(|| format!("{flag} needs a value").into())
        };
        match flag {
            "--web-path" => {
                options.web_path = Some(value()?.to_string());
                index += 2;
            }
            "--php" => {
                options.php = Some(value()?.to_string());
                index += 2;
            }
            "--target-kind" => {
                options.target_kind = Some(value()?.to_string());
                index += 2;
            }
            "--php-ini" => {
                let raw = value()?;
                let (key, val) = raw.split_once('=').ok_or("--php-ini needs KEY=VALUE")?;
                settings.insert(key.trim().to_string(), val.trim().to_string());
                settings_changed = true;
                index += 2;
            }
            "--php-ext" => {
                for name in value()?.split(',') {
                    let name = name.trim();
                    if !name.is_empty() {
                        extensions.push(name.to_string());
                    }
                }
                extensions_changed = true;
                index += 2;
            }
            "--clear-php-settings" => {
                settings.clear();
                settings_changed = true;
                options.php_settings_json = Some("{}".to_string());
                index += 1;
            }
            "--clear-php-extensions" => {
                extensions.clear();
                extensions_changed = true;
                options.php_extensions_json = Some("[]".to_string());
                index += 1;
            }
            "--static" => {
                options.target_kind = Some("static".to_string());
                index += 1;
            }
            "--spa" | "--spa-fallback" => {
                options.spa_fallback = Some(true);
                index += 1;
            }
            "--no-spa" => {
                options.spa_fallback = Some(false);
                index += 1;
            }
            "--app" => {
                let name = value()?;
                let app = store
                    .app_by_name(user_id, name)?
                    .ok_or_else(|| format!("app `{name}` does not exist"))?;
                options.target_kind = Some("app".to_string());
                options.app_id = Some(app.id);
                if app.port.is_some() && options.target_port.is_none() {
                    options.target_port = app.port;
                }
                index += 2;
            }
            "--app-id" => {
                let id: i64 = value()?.parse()?;
                options.target_kind = Some("app".to_string());
                options.app_id = Some(id);
                index += 2;
            }
            "--port" => {
                let port: u16 = value()?.parse()?;
                options.target_port = Some(port);
                if options.target_kind.is_none() {
                    options.target_kind = Some("app".to_string());
                }
                index += 2;
            }
            "--tls-mode" | "--tls" => {
                options.tls_mode = Some(value()?.to_string());
                index += 2;
            }
            other => return Err(format!("unknown option `{other}`").into()),
        }
    }
    if settings_changed && options.php_settings_json.is_none() {
        options.php_settings_json = Some(serde_json::to_string(&settings)?);
    }
    if extensions_changed && options.php_extensions_json.is_none() {
        options.php_extensions_json = Some(serde_json::to_string(&extensions)?);
    }
    Ok(options)
}

fn backup(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    let json = json_flag(args);
    let args: Vec<&String> = args.iter().filter(|arg| arg.as_str() != "--json").collect();
    match args.first().map(|arg| arg.as_str()) {
        Some("list") => {
            let id = resolve_user(&store, args.get(1).ok_or("backup list needs a username or id")?)?;
            no_extra_args(&args, 2, "usage: backup list <user> [--json]")?;
            if store.user(id)?.is_none() {
                return Err(format!("user {id} does not exist").into());
            }
            let jobs = store.account_backups(id)?;
            if json {
                print_json(serde_json::json!(jobs
                    .iter()
                    .map(present::account_backup)
                    .collect::<Vec<_>>()));
            } else {
                for job in jobs {
                    println!(
                        "{} user={} op={} status={} stage={} progress={} archive={} size={} error={}",
                        job.id,
                        job.user_id,
                        job.operation,
                        job.status,
                        job.stage,
                        job.progress,
                        job.archive_path,
                        job.size_bytes,
                        job.error
                    );
                }
            }
            Ok(())
        }
        Some("create") => {
            let id = resolve_user(&store, args.get(1).ok_or("backup create needs a username or id")?)?;
            no_extra_args(&args, 2, "usage: backup create <user> [--json]")?;
            let job = control::create_account_backup(&mut store, &config, id, None, now()?)?;
            if json {
                print_json(present::account_backup(&job));
            } else {
                println!("backup job {} queued for user {} ({})", job.id, id, job.status);
            }
            Ok(())
        }
        Some("restore") => {
            let id = resolve_user(&store, args.get(1).ok_or("backup restore needs a username or id")?)?;
            let mut backup_id = None;
            let mut archive_path: Option<&str> = None;
            let mut confirm = false;
            let mut index = 2;
            while index < args.len() {
                match args[index].as_str() {
                    "--backup-id" => {
                        let value = args.get(index + 1).ok_or("--backup-id needs a value")?;
                        backup_id = Some(
                            value
                                .parse::<i64>()
                                .map_err(|_| "--backup-id must be an integer")?,
                        );
                        index += 2;
                    }
                    "--archive-path" => {
                        archive_path = Some(
                            args.get(index + 1)
                                .ok_or("--archive-path needs a value")?
                                .as_str(),
                        );
                        index += 2;
                    }
                    "--confirm" => {
                        confirm = true;
                        index += 1;
                    }
                    other => return Err(format!("unknown backup restore option `{other}`").into()),
                }
            }
            let job = control::restore_account_backup(
                &mut store,
                &config,
                id,
                backup_id,
                archive_path,
                confirm,
                None,
                now()?,
            )?;
            if json {
                print_json(present::account_backup(&job));
            } else {
                println!(
                    "restore job {} queued for user {} from {} ({})",
                    job.id, id, job.archive_path, job.status
                );
            }
            Ok(())
        }
        _ => Err("usage: backup list <user> | backup create <user> | backup restore <user> --backup-id N | --archive-path PATH --confirm [--json]".into()),
    }
}

fn domain(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    let json = json_flag(args);
    let args: Vec<&String> = args.iter().filter(|arg| arg.as_str() != "--json").collect();
    if args.first().map(|arg| arg.as_str()) == Some("route") {
        return domain_route(&config, &mut store, &args[1..], json);
    }
    match args.first().map(|arg| arg.as_str()) {
        Some("add") => {
            let id = resolve_user(&store, args.get(1).ok_or("domain add needs a username or id")?)?;
            let host = args.get(2).ok_or("domain add needs a host")?;
            let options = parse_domain_options(&store, id, &args, 3)?;
            let domain = control::create_domain_with_options(
                &mut store,
                &config,
                id,
                host,
                &options,
                None,
                now()?,
            )?;
            if json {
                print_json(present::domain(&domain));
            } else {
                println!(
                    "domain {} -> user {} kind={} web_path={} php={} tls={}/{} ({})",
                    domain.host,
                    id,
                    domain.target_kind,
                    domain.web_path,
                    domain.php,
                    domain.tls_mode,
                    domain.tls_status,
                    domain.status
                );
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
        Some("update") => {
            let id = resolve_user(&store, args.get(1).ok_or("domain update needs a username or id")?)?;
            let host = args.get(2).ok_or("domain update needs a host")?;
            let options = parse_domain_options(&store, id, &args, 3)?;
            if options == (control::DomainOptions::default()) {
                return Err("domain update needs at least one option".into());
            }
            let domain = control::update_domain_with_options(
                &mut store,
                &config,
                id,
                host,
                &options,
                None,
                now()?,
            )?;
            if json {
                print_json(present::domain(&domain));
            } else {
                println!(
                    "domain {} user={} kind={} web_path={} php={} tls={}/{}",
                    domain.host, domain.user_id, domain.target_kind, domain.web_path, domain.php, domain.tls_mode, domain.tls_status
                );
            }
            Ok(())
        }
        Some("verify") => {
            let host = args.get(1).ok_or("domain verify needs a host")?;
            no_extra_args(&args, 2, "usage: domain verify <host> [--json]")?;
            let (host, user_id) =
                control::verify_domain(&mut store, &config, host, None, now()?)?;
            if json {
                print_json(json!({ "host": host, "user_id": user_id, "queued": true }));
            } else {
                println!("verification queued for {host}");
            }
            Ok(())
        }
        Some("tls-custom") => {
            let id = resolve_user(
                &store,
                args.get(1).ok_or("domain tls-custom needs a username or id")?,
            )?;
            let host = args.get(2).ok_or("domain tls-custom needs a host")?;
            let mut cert_pem: Option<String> = None;
            let mut key_pem: Option<String> = None;
            let mut clear = false;
            let mut index = 3;
            while index < args.len() {
                match args[index].as_str() {
                    "--clear" => {
                        clear = true;
                        index += 1;
                    }
                    "--cert-file" => {
                        let path = args.get(index + 1).ok_or("--cert-file needs a path")?;
                        cert_pem = Some(fs::read_to_string(path).map_err(|error| {
                            format!("cannot read certificate file {path}: {error}")
                        })?);
                        index += 2;
                    }
                    "--key-file" => {
                        let path = args.get(index + 1).ok_or("--key-file needs a path")?;
                        key_pem = Some(
                            fs::read_to_string(path)
                                .map_err(|error| format!("cannot read key file {path}: {error}"))?,
                        );
                        index += 2;
                    }
                    other => return Err(format!("unknown domain tls-custom option `{other}`").into()),
                }
            }
            if clear && (cert_pem.is_some() || key_pem.is_some()) {
                return Err("domain tls-custom accepts either --clear or certificate/key files".into());
            }
            if !clear && (cert_pem.is_none() || key_pem.is_none()) {
                return Err(
                    "domain tls-custom needs --cert-file and --key-file (or --clear)".into()
                );
            }
            let cert = cert_pem.unwrap_or_default();
            let key = key_pem.unwrap_or_default();
            let domain = control::set_domain_custom_tls(
                &mut store,
                &config,
                id,
                host,
                &cert,
                &key,
                None,
                now()?,
            )?;
            if json {
                print_json(present::domain(&domain));
            } else {
                println!(
                    "domain {} tls source={} mode={} status={}",
                    domain.host, domain.tls_source, domain.tls_mode, domain.tls_status
                );
            }
            Ok(())
        }
        Some("remove") => {
            let host = args.get(1).ok_or("domain remove needs a host")?;
            no_extra_args(&args, 2, "usage: domain remove <host> [--json]")?;
            let (host, _) = control::delete_domain(&mut store, &config, host, None, now()?)?;
            if json {
                print_json(json!({ "host": host, "removed": true }));
            } else {
                println!("domain {host} removed");
            }
            Ok(())
        }
        Some("list") => {
            no_extra_args(&args, 1, "usage: domain list [--json]")?;
            let domains = store.domains()?;
            if json {
                print_json(json!(domains.iter().map(present::domain).collect::<Vec<_>>()));
            } else {
                for domain in domains {
                    match domain.status.as_str() {
                        "verified" => println!(
                            "{} user={} kind={} web_path={} php={} app={} port={} tls={}/{} verified",
                            domain.host,
                            domain.user_id,
                            domain.target_kind,
                            domain.web_path,
                            domain.php,
                            domain.app_id.map(|id| id.to_string()).unwrap_or_else(|| "-".to_string()),
                            domain.target_port.map(|p| p.to_string()).unwrap_or_else(|| "-".to_string()),
                            domain.tls_mode,
                            domain.tls_status
                        ),
                        "failing" => println!(
                            "{} user={} kind={} web_path={} php={} failing (routing continues during grace)",
                            domain.host, domain.user_id, domain.target_kind, domain.web_path, domain.php
                        ),
                        _ => println!(
                            "{} user={} kind={} web_path={} php={} pending token={}",
                            domain.host, domain.user_id, domain.target_kind, domain.web_path, domain.php, domain.token
                        ),
                    }
                }
            }
            Ok(())
        }
        _ => Err("usage: domain add|update <user> <host> [target options] | domain route add|delete|list <user> <host> ... | domain verify <host> | domain tls-custom <user> <host> --cert-file PATH --key-file PATH | --clear | domain remove <host> | domain list".into()),
    }
}

fn domain_route(
    config: &config::Config,
    store: &mut store::Store,
    args: &[&String],
    json: bool,
) -> Result<(), Box<dyn Error>> {
    match args.first().map(|arg| arg.as_str()) {
        Some("list") => {
            let user_id = resolve_user(store, args.get(1).ok_or("domain route list needs a user")?)?;
            let host = args.get(2).ok_or("domain route list needs a host")?;
            no_extra_args(args, 3, "usage: domain route list <user> <host> [--json]")?;
            let domain = store
                .domain(host)?
                .filter(|domain| domain.user_id == user_id)
                .ok_or_else(|| format!("domain `{host}` does not exist for user {user_id}"))?;
            let routes = store.domain_path_routes(Some(&domain.host))?;
            if json {
                print_json(json!(routes.iter().map(present::domain_route).collect::<Vec<_>>()));
            } else {
                for route in routes {
                    println!(
                        "{} {} {} kind={} app={} port={} web_path={}",
                        route.id,
                        route.domain_host,
                        route.path_prefix,
                        route.target_kind,
                        route.app_id.map(|id| id.to_string()).unwrap_or_else(|| "-".to_string()),
                        route.target_port.map(|p| p.to_string()).unwrap_or_else(|| "-".to_string()),
                        route.web_path
                    );
                }
            }
            Ok(())
        }
        Some("add") => {
            let user_id = resolve_user(store, args.get(1).ok_or("domain route add needs a user")?)?;
            let host = args.get(2).ok_or("domain route add needs a host")?;
            let prefix = args.get(3).ok_or("domain route add needs a path prefix")?;
            let mut options = control::DomainRouteOptions {
                path_prefix: prefix.to_string(),
                target_kind: String::new(),
                app_id: None,
                target_port: None,
                web_path: None,
            };
            let mut index = 4;
            while index < args.len() {
                let flag = args[index].as_str();
                let value = || -> Result<&str, Box<dyn Error>> {
                    args.get(index + 1)
                        .map(|value| value.as_str())
                        .ok_or_else(|| format!("{flag} needs a value").into())
                };
                match flag {
                    "--static" => {
                        options.target_kind = "static".to_string();
                        index += 1;
                    }
                    "--app" => {
                        let app_name = value()?;
                        let app = store
                            .app_by_name(user_id, app_name)?
                            .ok_or_else(|| format!("app `{app_name}` does not exist"))?;
                        options.target_kind = "app".to_string();
                        options.app_id = Some(app.id);
                        if app.port.is_some() && options.target_port.is_none() {
                            options.target_port = app.port;
                        }
                        index += 2;
                    }
                    "--app-id" => {
                        options.target_kind = "app".to_string();
                        options.app_id = Some(value()?.parse()?);
                        index += 2;
                    }
                    "--port" => {
                        if options.target_kind.is_empty() {
                            options.target_kind = "app".to_string();
                        }
                        options.target_port = Some(value()?.parse()?);
                        index += 2;
                    }
                    "--web-path" => {
                        options.web_path = Some(value()?.to_string());
                        index += 2;
                    }
                    other => return Err(format!("unknown option `{other}`").into()),
                }
            }
            if options.target_kind.is_empty() {
                return Err("domain route add needs --static, --app or --port".into());
            }
            let route = control::add_domain_route(
                store,
                config,
                user_id,
                host,
                &options,
                None,
                now()?,
            )?;
            if json {
                print_json(present::domain_route(&route));
            } else {
                println!(
                    "route {} {} {} kind={}",
                    route.id, route.domain_host, route.path_prefix, route.target_kind
                );
            }
            Ok(())
        }
        Some("delete") => {
            let user_id = resolve_user(store, args.get(1).ok_or("domain route delete needs a user")?)?;
            let host = args.get(2).ok_or("domain route delete needs a host")?;
            let route_id: i64 = args
                .get(3)
                .ok_or("domain route delete needs a route id")?
                .parse()?;
            no_extra_args(
                args,
                4,
                "usage: domain route delete <user> <host> <route-id> [--json]",
            )?;
            control::delete_domain_route(store, config, user_id, host, route_id, None, now()?)?;
            if json {
                print_json(json!({"id": route_id, "removed": true}));
            } else {
                println!("route {route_id} removed from {host}");
            }
            Ok(())
        }
        _ => Err("usage: domain route list <user> <host> | domain route add <user> <host> <prefix> --static --web-path P | --app NAME | --port N | domain route delete <user> <host> <route-id>".into()),
    }
}

#[allow(clippy::cognitive_complexity)]
#[allow(clippy::cognitive_complexity)]
fn files_command(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    let json = json_flag(args);
    let args: Vec<&String> = args.iter().filter(|arg| arg.as_str() != "--json").collect();
    let (kind, user_value, path, mode) = match args.first().map(|arg| arg.as_str()) {
        Some("chmod") => {
            if args.len() != 4 {
                return Err("usage: files chmod <user> <path> <mode> [--json]".into());
            }
            (
                "chmod".to_string(),
                args[1].as_str(),
                args[2].clone(),
                Some(args[3].clone()),
            )
        }
        Some("compress") => {
            if args.len() != 3 {
                return Err("usage: files compress <user> <path> [--json]".into());
            }
            (
                "compress".to_string(),
                args[1].as_str(),
                args[2].clone(),
                None,
            )
        }
        Some("extract") => {
            if args.len() != 3 {
                return Err("usage: files extract <user> <path> [--json]".into());
            }
            ("extract".to_string(), args[1].as_str(), args[2].clone(), None)
        }
        Some("operation") => {
            if args.len() < 2 {
                return Err("usage: files operation <user> --kind K --path P [--mode M]".into());
            }
            let mut index = 2;
            let mut kind = String::new();
            let mut path = String::new();
            let mut mode = None;
            while index < args.len() {
                match args[index].as_str() {
                    "--kind" => {
                        kind = args
                            .get(index + 1)
                            .ok_or("--kind needs a value")?
                            .to_string();
                        index += 2;
                    }
                    "--path" => {
                        path = args
                            .get(index + 1)
                            .ok_or("--path needs a value")?
                            .to_string();
                        index += 2;
                    }
                    "--mode" => {
                        mode = Some(
                            args.get(index + 1)
                                .ok_or("--mode needs a value")?
                                .to_string(),
                        );
                        index += 2;
                    }
                    other => return Err(format!("unknown files operation option `{other}`").into()),
                }
            }
            if kind.is_empty() || path.is_empty() {
                return Err("files operation needs --kind and --path".into());
            }
            (kind, args[1].as_str(), path, mode)
        }
        _ => {
            return Err(
                "usage: files chmod <user> <path> <mode> | files compress <user> <path> | files extract <user> <path> | files operation <user> --kind K --path P [--mode M]"
                    .into(),
            )
        }
    };
    let user_id = resolve_user(&store, user_value)?;
    let outcome = control::request_file_operation(
        &mut store,
        &config,
        user_id,
        &kind,
        &path,
        mode.as_deref(),
        None,
        30_000,
        now()?,
    )?;
    if json {
        print_json(json!({
            "id": outcome.id,
            "status": outcome.status,
            "message": outcome.message,
        }));
    } else {
        println!("{}", outcome.message);
    }
    Ok(())
}

fn php_command(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let json = json_flag(args);
    let args: Vec<&String> = args.iter().filter(|arg| arg.as_str() != "--json").collect();
    match args.first().map(|arg| arg.as_str()) {
        Some("versions") => {
            if args.len() > 1 {
                return Err("usage: php versions [--json]".into());
            }
            let infos = r3panel::php::version_infos(&config);
            if json {
                print_json(json!(infos
                    .iter()
                    .map(present::php_version)
                    .collect::<Vec<_>>()));
            } else {
                for info in infos {
                    println!(
                        "{} extensions={}",
                        info.version,
                        info.global_extensions.join(",")
                    );
                }
            }
        }
        Some("status") => {
            if args.len() > 1 {
                return Err("usage: php status [--json]".into());
            }
            let database = config.state_dir.join("state.db");
            let mut store = store::Store::open(&database)?;
            store.migrate()?;
            let runtime = r3panel::php_runtime::runtime(&store, &config, now()?)?;
            if json {
                print_json(r3panel::php_runtime::runtime_json(&runtime));
            } else {
                println!("{}", r3panel::php_runtime::runtime_summary(&runtime));
                for version in &runtime.versions {
                    println!(
                        "php {} service={} running={} eol={} active_until={} security_until={} failed_pools={} active_children={}",
                        version.version,
                        version.service,
                        version.running,
                        version.eol_status,
                        version.active_end,
                        version.security_end,
                        version.failed_pools,
                        version.active_children
                    );
                }
                for pool in &runtime.pools {
                    println!(
                        "pool user={} php={} mode={} running={} failed={} max_children={} active_children={} memory_bytes={} slowlog={} error_log={}",
                        pool.username,
                        pool.php,
                        pool.mode,
                        pool.running,
                        pool.failed,
                        pool.max_children,
                        pool.active_children,
                        pool.memory_bytes,
                        pool.slowlog_path,
                        pool.error_log_path
                    );
                }
            }
        }
        Some("reload") => {
            if args.len() > 1 {
                return Err("usage: php reload [--json]".into());
            }
            let database = config.state_dir.join("state.db");
            let mut store = store::Store::open(&database)?;
            store.migrate()?;
            let outcome = control::request_php_reload(
                &mut store,
                &config,
                None,
                30_000,
                now()?,
            )?;
            if json {
                print_json(json!({
                    "status": outcome.status,
                    "message": outcome.message,
                }));
            } else {
                println!("{} ({})", outcome.message, outcome.status);
            }
        }
        Some("inventory") => {
            if args.len() > 1 {
                return Err("usage: php inventory [--json]".into());
            }
            let rows: Vec<Value> = config
                .php_versions
                .iter()
                .map(|version| {
                    let binary = config.php_cli_bin.replace("{version}", version);
                    let binary_exists = Path::new(&binary).is_file();
                    let service = config.php_fpm_service.replace("{version}", version);
                    let pool_dir = config.php_pool_dir.replace("{version}", version);
                    let pool_dir_exists = Path::new(&pool_dir).is_dir();
                    let mut modules = Vec::new();
                    let mut module_error: Option<String> = None;
                    if binary_exists {
                        match Command::new(&binary).arg("-m").output() {
                            Ok(output) if output.status.success() => {
                                for line in String::from_utf8_lossy(&output.stdout).lines() {
                                    let name = line.trim().to_ascii_lowercase();
                                    if !name.is_empty()
                                        && name != "[php modules]"
                                        && !name.starts_with('[')
                                    {
                                        modules.push(name);
                                    }
                                }
                            }
                            Ok(output) => {
                                module_error = Some(format!("php -m exited {}", output.status));
                            }
                            Err(error) => module_error = Some(format!("php -m: {error}")),
                        }
                    }
                    modules.sort();
                    modules.dedup();
                    let configured = r3panel::php::global_extensions(version);
                    let missing_baseline: Vec<&str> = r3panel::php::BASELINE_EXTENSIONS
                        .iter()
                        .copied()
                        .filter(|name| !modules.iter().any(|module| module == name))
                        .collect();
                    let configured_missing: Vec<&str> = missing_baseline
                        .iter()
                        .copied()
                        .filter(|name| !configured.iter().any(|module| module == name))
                        .collect();
                    json!({
                        "version": version,
                        "binary": binary,
                        "binary_exists": binary_exists,
                        "fpm_service": service,
                        "pool_dir": pool_dir,
                        "pool_dir_exists": pool_dir_exists,
                        "modules": modules,
                        "configured_extensions": configured,
                        "missing_baseline": missing_baseline,
                        "configured_missing": configured_missing,
                        "module_error": module_error,
                    })
                })
                .collect();
            if json {
                print_json(json!(rows));
            } else {
                for row in rows {
                    println!(
                        "php {} binary={} service={} pool_dir={} modules={} missing={}",
                        row["version"].as_str().unwrap_or(""),
                        if row["binary_exists"].as_bool().unwrap_or(false) {
                            "present"
                        } else {
                            "missing"
                        },
                        row["fpm_service"].as_str().unwrap_or(""),
                        if row["pool_dir_exists"].as_bool().unwrap_or(false) {
                            "present"
                        } else {
                            "missing"
                        },
                        row["modules"]
                            .as_array()
                            .map(|values| values
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(","))
                            .unwrap_or_default(),
                        row["missing_baseline"]
                            .as_array()
                            .map(|values| values
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(","))
                            .unwrap_or_default()
                    );
                }
            }
        }
        _ => {
            return Err(
                "usage: php versions [--json] | php inventory [--json] | php status [--json] | php reload [--json]"
                    .into(),
            )
        }
    }
    Ok(())
}

fn key(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    let json = json_flag(args);
    let args: Vec<&String> = args.iter().filter(|arg| arg.as_str() != "--json").collect();
    match args.first().map(|arg| arg.as_str()) {
        Some("list") => {
            let id = resolve_user(&store, args.get(1).ok_or("key list needs a username or id")?)?;
            no_extra_args(&args, 2, "usage: key list <user> [--json]")?;
            if store.user(id)?.is_none() {
                return Err(format!("user {id} does not exist").into());
            }
            let keys = store.user_keys(id)?;
            if json {
                print_json(json!(keys.iter().map(present::user_key).collect::<Vec<_>>()));
            } else {
                for key in keys {
                    println!("{} {} {} {}", key.id, key.user_id, key.name, key.fingerprint);
                }
            }
            Ok(())
        }
        Some("add") => {
            let id = resolve_user(&store, args.get(1).ok_or("key add needs a username or id")?)?;
            let name = args.get(2).ok_or("key add needs a name")?;
            let parts: Vec<&str> = args.iter().skip(3).map(|arg| arg.as_str()).collect();
            if parts.is_empty() {
                return Err("key add needs a public key".into());
            }
            let key = control::add_user_key(
                &mut store,
                &config,
                id,
                name,
                &parts.join(" "),
                None,
                now()?,
            )?;
            if json {
                print_json(present::user_key(&key));
            } else {
                println!(
                    "key {} user={} name={} fingerprint={}",
                    key.id, key.user_id, key.name, key.fingerprint
                );
            }
            Ok(())
        }
        Some("remove") => {
            let id = resolve_user(&store, args.get(1).ok_or("key remove needs a username or id")?)?;
            no_extra_args(&args, 3, "usage: key remove <user> <key-id> [--json]")?;
            let key_id: i64 = args
                .get(2)
                .ok_or("key remove needs a key id")?
                .parse()
                .map_err(|_| "key id must be a number")?;
            if key_id <= 0 {
                return Err("key id must be positive".into());
            }
            control::remove_user_key(&mut store, &config, id, key_id, None, now()?)?;
            if json {
                print_json(json!({ "id": key_id, "removed": true }));
            } else {
                println!("key {key_id} removed from user {id}");
            }
            Ok(())
        }
        _ => Err("usage: key list <user> | key add <user> <name> <public-key> | key remove <user> <key-id>".into()),
    }
}

fn database(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    let json = json_flag(args);
    let args: Vec<&String> = args.iter().filter(|arg| arg.as_str() != "--json").collect();
    match args.first().map(|arg| arg.as_str()) {
        Some("list") => {
            let id = resolve_user(&store, args.get(1).ok_or("database list needs a username or id")?)?;
            no_extra_args(&args, 2, "usage: database list <user> [--json]")?;
            if store.user(id)?.is_none() {
                return Err(format!("user {id} does not exist").into());
            }
            let databases: Vec<store::UserDatabase> = store
                .user_databases(id)?
                .into_iter()
                .filter(|database| database.state == "active")
                .collect();
            if json {
                print_json(json!(databases
                    .iter()
                    .map(present::user_database)
                    .collect::<Vec<_>>()));
            } else {
                for database in databases {
                    println!(
                        "{} {} {} password_user={} version={}",
                        database.id,
                        database.user_id,
                        database.name,
                        database.password_user,
                        database.password_version
                    );
                }
            }
            Ok(())
        }
        Some("add") => {
            let id = resolve_user(&store, args.get(1).ok_or("database add needs a username or id")?)?;
            let name = args.get(2).ok_or("database add needs a name")?;
            let mut password_user = false;
            for arg in args.iter().skip(3) {
                match arg.as_str() {
                    "--password-user" => password_user = true,
                    other => return Err(format!("unknown database add option `{other}`").into()),
                }
            }
            let database = control::add_user_database(
                &mut store,
                &config,
                id,
                name,
                password_user,
                None,
                now()?,
            )?;
            if json {
                print_json(present::user_database(&database));
            } else {
                println!(
                    "database {} user={} name={} password_user={}",
                    database.id,
                    database.user_id,
                    database.name,
                    database.password_user
                );
            }
            Ok(())
        }
        Some("remove") => {
            let id = resolve_user(&store, args.get(1).ok_or("database remove needs a username or id")?)?;
            no_extra_args(
                &args,
                3,
                "usage: database remove <user> <db-id> [--json]",
            )?;
            let database_id: i64 = args
                .get(2)
                .ok_or("database remove needs a database id")?
                .parse()
                .map_err(|_| "database id must be a number")?;
            if database_id <= 0 {
                return Err("database id must be positive".into());
            }
            control::delete_user_database(&mut store, &config, id, database_id, None, now()?)?;
            if json {
                print_json(json!({ "id": database_id, "deleting": true }));
            } else {
                println!("database {database_id} queued for deletion for user {id}");
            }
            Ok(())
        }
        Some("enable-password") | Some("disable-password") => {
            let enabled = args[0] == "enable-password";
            let id = resolve_user(&store, args.get(1).ok_or("database password option needs a username or id")?)?;
            no_extra_args(
                &args,
                3,
                "usage: database enable-password|disable-password <user> <db-id> [--json]",
            )?;
            let database_id: i64 = args
                .get(2)
                .ok_or("database password option needs a database id")?
                .parse()
                .map_err(|_| "database id must be a number")?;
            if database_id <= 0 {
                return Err("database id must be positive".into());
            }
            let database = control::set_database_password_user(
                &mut store,
                &config,
                id,
                database_id,
                enabled,
                None,
                now()?,
            )?;
            if json {
                print_json(present::user_database(&database));
            } else {
                println!(
                    "database {} {} password_user={}",
                    database.id, database.name, database.password_user
                );
            }
            Ok(())
        }
        Some("rotate") => {
            let id = resolve_user(&store, args.get(1).ok_or("database rotate needs a username or id")?)?;
            no_extra_args(
                &args,
                3,
                "usage: database rotate <user> <db-id> [--json]",
            )?;
            let database_id: i64 = args
                .get(2)
                .ok_or("database rotate needs a database id")?
                .parse()
                .map_err(|_| "database id must be a number")?;
            let credentials = control::rotate_database_password(
                &mut store,
                &config,
                id,
                database_id,
                None,
                now()?,
            )?;
            if json {
                print_json(present::database_credentials(&credentials));
            } else {
                println!(
                    "database {database_id} username={} password={} version={}",
                    credentials.username, credentials.password, credentials.version
                );
            }
            Ok(())
        }
        Some("password") => {
            let id = resolve_user(&store, args.get(1).ok_or("database password needs a username or id")?)?;
            no_extra_args(
                &args,
                3,
                "usage: database password <user> <db-id> [--json]",
            )?;
            let database_id: i64 = args
                .get(2)
                .ok_or("database password needs a database id")?
                .parse()
                .map_err(|_| "database id must be a number")?;
            let credentials = control::reveal_database_password(
                &mut store,
                &config,
                id,
                database_id,
                None,
                now()?,
            )?;
            if json {
                print_json(present::database_credentials(&credentials));
            } else {
                println!(
                    "database {database_id} username={} password={} version={}",
                    credentials.username, credentials.password, credentials.version
                );
            }
            Ok(())
        }
        Some("backups") => {
            let id = resolve_user(&store, args.get(1).ok_or("database backups needs a username or id")?)?;
            no_extra_args(
                &args,
                3,
                "usage: database backups <user> <db-id> [--json]",
            )?;
            let database_id: i64 = args
                .get(2)
                .ok_or("database backups needs a database id")?
                .parse()
                .map_err(|_| "database id must be a number")?;
            let backups = control::list_database_backups(&store, id, database_id)?;
            if json {
                print_json(json!(backups
                    .iter()
                    .map(present::database_backup)
                    .collect::<Vec<_>>()));
            } else {
                for backup in backups {
                    println!(
                        "{} {} label='{}' status={} size={} sha256={} created_at={}",
                        backup.id,
                        backup.database_id,
                        backup.label,
                        backup.status,
                        backup.size_bytes,
                        backup.checksum_sha256,
                        backup.created_at
                    );
                }
            }
            Ok(())
        }
        Some("backup-add") => {
            let id = resolve_user(&store, args.get(1).ok_or("database backup-add needs a username or id")?)?;
            let database_id: i64 = args
                .get(2)
                .ok_or("database backup-add needs a database id")?
                .parse()
                .map_err(|_| "database id must be a number")?;
            let label = args.get(3).ok_or("database backup-add needs a label")?;
            let mut size_bytes = 0u64;
            let mut checksum = None;
            let mut status = None;
            let mut index = 4;
            while index < args.len() {
                match args[index].as_str() {
                    "--size-bytes" => {
                        size_bytes = args
                            .get(index + 1)
                            .ok_or("--size-bytes needs a value")?
                            .parse()?;
                        index += 2;
                    }
                    "--sha256" | "--checksum-sha256" => {
                        checksum = Some(
                            args.get(index + 1)
                                .ok_or("--sha256 needs a value")?
                                .as_str(),
                        );
                        index += 2;
                    }
                    "--status" => {
                        status = Some(
                            args.get(index + 1)
                                .ok_or("--status needs a value")?
                                .as_str(),
                        );
                        index += 2;
                    }
                    other => return Err(format!("unknown backup-add option `{other}`").into()),
                }
            }
            let backup = control::add_database_backup(
                &mut store,
                id,
                database_id,
                label,
                size_bytes,
                checksum,
                status,
                None,
                now()?,
            )?;
            if json {
                print_json(present::database_backup(&backup));
            } else {
                println!(
                    "backup {} database={} label='{}' status={}",
                    backup.id, backup.database_id, backup.label, backup.status
                );
            }
            Ok(())
        }
        Some("backup-remove") => {
            let id = resolve_user(&store, args.get(1).ok_or("database backup-remove needs a username or id")?)?;
            no_extra_args(
                &args,
                4,
                "usage: database backup-remove <user> <db-id> <backup-id> [--json]",
            )?;
            let database_id: i64 = args
                .get(2)
                .ok_or("database backup-remove needs a database id")?
                .parse()
                .map_err(|_| "database id must be a number")?;
            let backup_id: i64 = args
                .get(3)
                .ok_or("database backup-remove needs a backup id")?
                .parse()
                .map_err(|_| "backup id must be a number")?;
            control::remove_database_backup(
                &mut store,
                id,
                database_id,
                backup_id,
                None,
                now()?,
            )?;
            if json {
                print_json(json!({ "id": backup_id, "removed": true }));
            } else {
                println!("backup {backup_id} removed");
            }
            Ok(())
        }
        _ => Err("usage: database list <user> | add <user> <name> [--password-user] | remove <user> <db-id> | enable-password|disable-password|rotate|password <user> <db-id> | backups|backup-add|backup-remove <user> <db-id> ...".into()),
    }
}

fn cron(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    let json = json_flag(args);
    let args: Vec<&String> = args.iter().filter(|arg| arg.as_str() != "--json").collect();
    match args.first().map(|arg| arg.as_str()) {
        Some("list") => {
            let id = resolve_user(&store, args.get(1).ok_or("cron list needs a username or id")?)?;
            no_extra_args(&args, 2, "usage: cron list <user> [--json]")?;
            if store.user(id)?.is_none() {
                return Err(format!("user {id} does not exist").into());
            }
            let jobs = store.cron_jobs(id)?;
            if json {
                print_json(json!(jobs.iter().map(present::cron_job).collect::<Vec<_>>()));
            } else {
                for job in jobs {
                    println!(
                        "{} {} enabled={} timeout={}s memory={}MiB schedule='{}' command={}",
                        job.id,
                        job.user_id,
                        job.enabled,
                        job.timeout_seconds,
                        job.memory_mb,
                        job.schedule,
                        job.command
                    );
                }
            }
            Ok(())
        }
        Some("add") => {
            let id = resolve_user(&store, args.get(1).ok_or("cron add needs a username or id")?)?;
            let mut index = 2;
            let mut timeout_seconds = None;
            let mut memory_mb = None;
            let mut enabled = true;
            while index < args.len() {
                match args[index].as_str() {
                    "--timeout" => {
                        timeout_seconds = Some(
                            args.get(index + 1)
                                .ok_or("--timeout needs seconds")?
                                .parse()?,
                        );
                        index += 2;
                    }
                    "--memory-mb" => {
                        memory_mb = Some(
                            args.get(index + 1)
                                .ok_or("--memory-mb needs MiB")?
                                .parse()?,
                        );
                        index += 2;
                    }
                    "--enabled" => {
                        enabled = parse_bool(args.get(index + 1).ok_or("--enabled needs true or false")?)?;
                        index += 2;
                    }
                    "--disabled" => {
                        enabled = false;
                        index += 1;
                    }
                    other if other.starts_with("--") => {
                        return Err(format!("unknown cron add option `{other}`").into());
                    }
                    _ => break,
                }
            }
            let schedule = args.get(index).ok_or("cron add needs a quoted schedule")?;
            let parts: Vec<&str> = args.iter().skip(index + 1).map(|arg| arg.as_str()).collect();
            if parts.is_empty() {
                return Err("cron add needs a command".into());
            }
            let command = parts.join(" ");
            let job = control::add_cron_job(
                &mut store,
                &config,
                id,
                &control::CronJobFields {
                    schedule: Some(schedule),
                    command: Some(&command),
                    enabled: Some(enabled),
                    timeout_seconds,
                    memory_mb,
                },
                None,
                now()?,
            )?;
            if json {
                print_json(present::cron_job(&job));
            } else {
                println!(
                    "cron {} user={} enabled={} timeout={}s memory={}MiB schedule='{}' command={}",
                    job.id,
                    job.user_id,
                    job.enabled,
                    job.timeout_seconds,
                    job.memory_mb,
                    job.schedule,
                    job.command
                );
            }
            Ok(())
        }
        Some("update") => {
            let id = resolve_user(
                &store,
                args.get(1).ok_or("cron update needs a username or id")?,
            )?;
            let job_id: i64 = args
                .get(2)
                .ok_or("cron update needs a job id")?
                .parse()
                .map_err(|_| "job id must be a number")?;
            if job_id <= 0 {
                return Err("job id must be positive".into());
            }
            let mut schedule: Option<String> = None;
            let mut command: Option<String> = None;
            let mut enabled: Option<bool> = None;
            let mut timeout_seconds = None;
            let mut memory_mb = None;
            let mut index = 3;
            let mut changed = false;
            while index < args.len() {
                match args[index].as_str() {
                    "--schedule" => {
                        schedule = Some(
                            args.get(index + 1)
                                .ok_or("--schedule needs a value")?
                                .to_string(),
                        );
                        index += 2;
                        changed = true;
                    }
                    "--command" => {
                        command = Some(
                            args.get(index + 1)
                                .ok_or("--command needs a value")?
                                .to_string(),
                        );
                        index += 2;
                        changed = true;
                    }
                    "--enabled" => {
                        enabled = Some(parse_bool(
                            args.get(index + 1)
                                .ok_or("--enabled needs true or false")?,
                        )?);
                        index += 2;
                        changed = true;
                    }
                    "--enable" => {
                        enabled = Some(true);
                        index += 1;
                        changed = true;
                    }
                    "--disable" => {
                        enabled = Some(false);
                        index += 1;
                        changed = true;
                    }
                    "--timeout" => {
                        timeout_seconds = Some(
                            args.get(index + 1)
                                .ok_or("--timeout needs seconds")?
                                .parse()?,
                        );
                        index += 2;
                        changed = true;
                    }
                    "--memory-mb" => {
                        memory_mb = Some(
                            args.get(index + 1)
                                .ok_or("--memory-mb needs MiB")?
                                .parse()?,
                        );
                        index += 2;
                        changed = true;
                    }
                    other => return Err(format!("unknown cron update option `{other}`").into()),
                }
            }
            if !changed {
                return Err("cron update needs at least one option".into());
            }
            let job = control::update_cron_job(
                &mut store,
                &config,
                id,
                job_id,
                &control::CronJobFields {
                    schedule: schedule.as_deref(),
                    command: command.as_deref(),
                    enabled,
                    timeout_seconds,
                    memory_mb,
                },
                None,
                now()?,
            )?;
            if json {
                print_json(present::cron_job(&job));
            } else {
                println!(
                    "cron {} user={} enabled={} timeout={}s memory={}MiB schedule='{}' command={}",
                    job.id,
                    job.user_id,
                    job.enabled,
                    job.timeout_seconds,
                    job.memory_mb,
                    job.schedule,
                    job.command
                );
            }
            Ok(())
        }
        Some("remove") => {
            let id = resolve_user(&store, args.get(1).ok_or("cron remove needs a username or id")?)?;
            no_extra_args(
                &args,
                3,
                "usage: cron remove <user> <job-id> [--json]",
            )?;
            let job_id: i64 = args
                .get(2)
                .ok_or("cron remove needs a job id")?
                .parse()
                .map_err(|_| "job id must be a number")?;
            if job_id <= 0 {
                return Err("job id must be positive".into());
            }
            control::remove_cron_job(&mut store, &config, id, job_id, None, now()?)?;
            if json {
                print_json(json!({ "id": job_id, "removed": true }));
            } else {
                println!("cron job {job_id} removed from user {id}");
            }
            Ok(())
        }
        Some(action @ ("enable" | "disable")) => {
            let id = resolve_user(&store, args.get(1).ok_or("cron action needs a username or id")?)?;
            no_extra_args(
                &args,
                3,
                "usage: cron enable|disable <user> <job-id> [--json]",
            )?;
            let job_id: i64 = args
                .get(2)
                .ok_or("cron action needs a job id")?
                .parse()
                .map_err(|_| "job id must be a number")?;
            if job_id <= 0 {
                return Err("job id must be positive".into());
            }
            let job = control::update_cron_job(
                &mut store,
                &config,
                id,
                job_id,
                &control::CronJobFields {
                    schedule: None,
                    command: None,
                    enabled: Some(action == "enable"),
                    timeout_seconds: None,
                    memory_mb: None,
                },
                None,
                now()?,
            )?;
            if json {
                print_json(present::cron_job(&job));
            } else {
                println!("cron {} enabled={}", job.id, job.enabled);
            }
            Ok(())
        }
        _ => Err("usage: cron list <user> | cron add <user> [--timeout S] [--memory-mb N] [--disabled] '<schedule>' <command...> | cron update <user> <job-id> [--schedule S] [--command C] [--enabled true|false|--enable|--disable] [--timeout S] [--memory-mb N] | cron remove <user> <job-id> | cron enable|disable <user> <job-id>".into()),
    }
}

fn parse_bool(value: &str) -> Result<bool, Box<dyn Error>> {
    match value {
        "true" | "yes" | "1" => Ok(true),
        "false" | "no" | "0" => Ok(false),
        _ => Err(format!("`{value}` must be true or false").into()),
    }
}

fn json_flag(args: &[String]) -> bool {
    args.iter().any(|argument| argument == "--json")
}

fn print_json(value: Value) {
    println!("{value}");
}

fn now() -> Result<i64, Box<dyn Error>> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64)
}

#[cfg(test)]
#[path = "r3panel/tests.rs"]
mod tests;
