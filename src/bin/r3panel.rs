//! r3panel: a minimal, auditable shared hosting panel.
//!
//! The binary has no network listener. It is a control plane: it owns panel
//! state, provisions tenants, and generates configuration for nginx, php-fpm
//! and systemd. Public traffic never enters this process.

#![forbid(unsafe_code)]

use r3panel::{config, domains, map, names, queue, quota, store, tenants};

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
  init                            create directories and the panel database
  doctor                          check configuration, state and paths
  version                         print the version
  tenant list                     list tenants
  tenant add <username> [--php V] [--quota-mb N]
                                  create a tenant and allocate its id
  tenant start <id>               provision or restart a tenant
  tenant stop <id>                stop requests and cron
  tenant delete <id> --yes        soft-delete; purged after the retention period
  tenant rename <id> <username>   change the display label
  domain add <id> <host>          bind a hostname to a tenant
  domain remove <host>            unbind a hostname
  domain list                     list bindings

Options:
  --config PATH                   configuration file (default /etc/r3panel/r3panel.conf)
";

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("r3panel: {error}");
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
        "init" => init(&config_path),
        "doctor" => doctor(&config_path),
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

fn init(config_path: &Path) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    for directory in [&config.state_dir, &config.run_dir] {
        fs::create_dir_all(directory)?;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o750))?;
    }
    if !config.tenant_root.is_dir() {
        return Err(format!(
            "tenant root {} must exist (see deploy/README.md)",
            config.tenant_root.display()
        )
        .into());
    }
    if let Some(parent) = config.nginx_map.parent() {
        if parent.is_dir() {
            if let Err(error) = map::write(&config.nginx_map, &map::render(&[], &config)) {
                eprintln!(
                    "warning: could not write {}: {error}",
                    config.nginx_map.display()
                );
            }
        }
    }
    let queue_dir = config.queue_dir();
    fs::create_dir_all(&queue_dir)?;
    fs::set_permissions(&queue_dir, fs::Permissions::from_mode(0o700))?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    let version = store.migrate()?;
    println!("initialised {}", config.state_dir.display());
    println!("database    {} (schema {version})", database.display());
    println!("tenants     {}", config.tenant_root.display());
    Ok(())
}

fn doctor(config_path: &Path) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    println!("config        {}", config_path.display());
    for (label, directory) in [
        ("state_dir", &config.state_dir),
        ("run_dir", &config.run_dir),
        ("tenant_root", &config.tenant_root),
    ] {
        match fs::metadata(directory) {
            Ok(meta) if meta.is_dir() => println!("{label:<13} {} ok", directory.display()),
            Ok(_) => {
                return Err(format!("{label} {} is not a directory", directory.display()).into())
            }
            Err(_) => println!("{label:<13} {} missing", directory.display()),
        }
    }
    let database = config.state_dir.join("state.db");
    if database.exists() {
        let mut store = store::Store::open(&database)?;
        println!(
            "database      {} schema {}",
            database.display(),
            store.migrate()?
        );
    } else {
        println!("database      {} missing (run init)", database.display());
    }
    if config.queue_dir().is_dir() {
        println!("queue         {} ok", config.queue_dir().display());
    } else {
        println!(
            "queue         {} missing (run init)",
            config.queue_dir().display()
        );
    }
    if config.nginx_map.exists() {
        println!("nginx map     {} ok", config.nginx_map.display());
    } else {
        println!(
            "nginx map     {} missing (warning)",
            config.nginx_map.display()
        );
    }
    Ok(())
}

fn tenant(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    match args.first().map(String::as_str) {
        Some("list") => {
            println!(
                "{:>6} {:<16} {:<6} {:<9} quota",
                "id", "username", "php", "state"
            );
            for tenant in store.tenants()? {
                println!(
                    "{:>6} {:<16} {:<6} {:<9} {} MiB",
                    tenant.id, tenant.username, tenant.php, tenant.state, tenant.quota_mb
                );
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
            if store.remove_domains_for(id)? > 0 {
                refresh_map(&config, &store)?;
            }
            transition(&config, &mut store, args, tenants::State::Deleting)
        }
        Some("rename") => {
            let id = parse_id(args.get(1).ok_or("tenant rename needs an id")?)?;
            let username = args.get(2).ok_or("tenant rename needs a username")?;
            tenants::validate_username(username)?;
            store.rename(id, username, now()?)?;
            println!("tenant {id} username={username}");
            Ok(())
        }
        Some("state") => {
            let id = parse_id(args.get(1).ok_or("tenant state needs an id")?)?;
            let state = tenants::State::parse(args.get(2).ok_or("tenant state needs a state")?)?;
            store.set_state(id, state, now()?)?;
            println!("tenant {id} state={}", state.as_str());
            Ok(())
        }
        _ => Err(
            "usage: tenant list | tenant add <username> | tenant rename <id> <username> | \
                  tenant state <id> <state>"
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
    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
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

    println!(
        "tenant {} username={} state={}",
        tenant.id, tenant.username, tenant.state
    );
    println!("  tree   {}", tenant.root);
    println!("  user   {}", names::unix_user(tenant.id));
    println!("  db     {}", names::database(tenant.id));
    println!("  timer  {}", names::cron_timer(tenant.id));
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
            match store.add_domain(&host, id) {
                Ok(()) => {}
                Err(store::StoreError::DuplicateDomain(_))
                    if store.domain_owner(&host)? == Some(id) => {}
                Err(error) => return Err(error.into()),
            }
            refresh_map(&config, &store)?;
            queue::enqueue(&config.run_dir, id)?;
            println!("domain {host} -> tenant {id}");
            Ok(())
        }
        Some("remove") => {
            let host = domains::normalize(args.get(1).ok_or("domain remove needs a host")?)?;
            let Some(id) = store.remove_domain(&host)? else {
                return Err(format!("domain {host} does not exist").into());
            };
            refresh_map(&config, &store)?;
            queue::enqueue(&config.run_dir, id)?;
            println!("domain {host} removed");
            Ok(())
        }
        Some("list") => {
            for (host, id) in store.domains()? {
                println!("{host} {id}");
            }
            Ok(())
        }
        _ => Err("usage: domain add <id> <host> | domain remove <host> | domain list".into()),
    }
}

fn refresh_map(config: &config::Config, store: &store::Store) -> Result<(), Box<dyn Error>> {
    let rows = store.domains()?;
    let content = map::render(&rows, config);
    map::write(&config.nginx_map, &content)?;
    Ok(())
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
    println!("tenant {id} state={}", state.as_str());
    Ok(())
}

fn parse_id(value: &str) -> Result<i64, Box<dyn Error>> {
    let id: i64 = value.parse().map_err(|_| "tenant id must be a number")?;
    tenants::validate_id(id)?;
    Ok(id)
}

fn now() -> Result<i64, Box<dyn Error>> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64)
}
