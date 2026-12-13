//! r3panel: a minimal, auditable multi-tenant control panel.
//!
//! The binary has no network listener. It is a control plane: it owns panel
//! state, provisions tenants, and generates configuration for Caddy, php-fpm
//! and systemd. Public traffic never enters this process.

#![forbid(unsafe_code)]

use r3panel::{config, names, quota, store, tenants};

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
  doctor                          check configuration, state and sockets
  version                         print the version
  tenant list                     list tenants
  tenant add <slug> [--php V] [--quota-mb N]
                                  register a tenant and allocate its uid
  tenant state <slug> <state>   starting|running|stopping|stopped|error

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
    for directory in [&config.state_dir, &config.run_dir, &config.tenant_root] {
        fs::create_dir_all(directory)?;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o750))?;
    }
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
                "{:<16} {:>6} {:<6} {:<9} quota",
                "tenant", "uid", "php", "state"
            );
            for tenant in store.tenants()? {
                println!(
                    "{:<16} {:>6} {:<6} {:<9} {} MiB",
                    tenant.slug, tenant.uid, tenant.php, tenant.state, tenant.quota_mb
                );
            }
            Ok(())
        }
        Some("add") => add_tenant(&config, &mut store, args),
        Some("state") => {
            let slug = args.get(1).ok_or("tenant state needs a slug")?;
            let state = tenants::State::parse(args.get(2).ok_or("tenant state needs a state")?)?;
            store.set_state(slug, state, now()?)?;
            println!("tenant {slug} state={}", state.as_str());
            Ok(())
        }
        _ => Err("usage: tenant list | tenant add <bot_id> | tenant state <slug> <state>".into()),
    }
}

fn add_tenant(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let slug = args.get(1).ok_or("tenant add needs a slug")?;
    tenants::validate_slug(slug)?;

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

    let root = names::tree(&config.tenant_root, slug);
    let root = root
        .to_str()
        .ok_or("tenant root is not valid UTF-8")?
        .to_string();

    let tenant = store.add_tenant(
        &store::NewTenant {
            slug: slug.clone(),
            root,
            php,
            quota_mb,
        },
        now()?,
        config.uid_base,
    )?;

    println!(
        "tenant {} uid={} state={}",
        tenant.slug, tenant.uid, tenant.state
    );
    println!("  tree   {}", tenant.root);
    println!("  user   {}", names::unix_user(&tenant.slug));
    println!("  db     {}", names::database(&tenant.slug));
    println!("  timer  {}", names::cron_timer(&tenant.slug));
    Ok(())
}

fn now() -> Result<i64, Box<dyn Error>> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64)
}
